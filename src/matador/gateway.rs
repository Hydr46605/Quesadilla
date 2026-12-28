use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use reqwest::Url;
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::handshake::client::Request;
use tokio_tungstenite::tungstenite::protocol::CloseFrame;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::tungstenite::{Bytes, Error as WebSocketError, Message};
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async_with_config};

use crate::error::{QuesadillaError, Result};
use crate::matador::events::{GatewayEvent, session_event};
use crate::matador::gateway_shard::GatewayShard;
use crate::matador::gateway_state::{
    GatewayReadState, GatewaySessionReadiness, READ_TIMEOUT, READY_TIMEOUT, ReconnectState,
};
use crate::matador::origin::validate_origin;
use crate::matador::token::BotToken;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const PING_WRITE_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_GATEWAY_MESSAGE_BYTES: usize = 8 * 1024 * 1024;
const MAX_GATEWAY_FRAME_BYTES: usize = 2 * 1024 * 1024;
const MAX_GATEWAY_WRITE_BUFFER_BYTES: usize = 256 * 1024;

type MatadorSocket = WebSocketStream<MaybeTlsStream<TcpStream>>;

/// One Matador WebSocket, optionally scoped to a zero-based shard.
pub struct MatadorGateway {
    base_url: Url,
    token: Arc<BotToken>,
    shard: Option<GatewayShard>,
}

struct SessionOutcome {
    readiness: GatewaySessionReadiness,
    result: Result<()>,
}

enum SocketRead {
    Message(std::result::Result<Message, WebSocketError>),
    Ended,
    PingSent,
}

enum MessageDisposition {
    Continue,
    ConnectionClosed,
}

impl MatadorGateway {
    pub fn new(base_url: Url, token: Arc<BotToken>, shard: Option<GatewayShard>) -> Self {
        Self {
            base_url,
            token,
            shard,
        }
    }

    /// Check one handshake and READY without reconnecting or dispatching interactions.
    pub async fn probe_ready(&self) -> Result<()> {
        let mut socket = self.connect().await?;
        let mut state = GatewayReadState::new();
        let mut discard = |_: GatewayEvent| std::future::ready(());
        while !state.is_ready() {
            let SocketRead::Message(message) = next_socket_message(&mut socket, &mut state).await?
            else {
                return Err(QuesadillaError::GatewayClosedBeforeReady);
            };
            let outcome = handle_socket_message(message, &mut discard, &mut state).await?;
            if matches!(outcome, MessageDisposition::ConnectionClosed) {
                return Err(QuesadillaError::GatewayClosedBeforeReady);
            }
        }
        tokio::time::timeout(PING_WRITE_TIMEOUT, socket.close(None))
            .await
            .map_err(|_| gateway_timeout_error("close", PING_WRITE_TIMEOUT))??;
        Ok(())
    }

    /// Deliver events in order after READY. The handler backpressures the socket;
    /// enqueue long-running work rather than waiting for it here.
    pub async fn listen<HandleEvent, EventFuture>(&self, mut on_event: HandleEvent) -> Result<()>
    where
        HandleEvent: FnMut(GatewayEvent) -> EventFuture,
        EventFuture: Future<Output = ()>,
    {
        let mut reconnect = ReconnectState::new();
        loop {
            let outcome = self.receive_events(&mut on_event).await;
            let result = match outcome.result {
                Err(error) if is_permanent_failure(&error) => return Err(error),
                result => result,
            };
            reconnect.record_connection_end(outcome.readiness)?;
            log_session_result(&result, &reconnect);
            reconnect.wait().await;
        }
    }

    async fn receive_events<HandleEvent, EventFuture>(
        &self,
        on_event: &mut HandleEvent,
    ) -> SessionOutcome
    where
        HandleEvent: FnMut(GatewayEvent) -> EventFuture,
        EventFuture: Future<Output = ()>,
    {
        let mut socket = match self.connect().await {
            Ok(socket) => socket,
            Err(error) => {
                return SessionOutcome {
                    readiness: GatewaySessionReadiness::NotReady,
                    result: Err(error),
                };
            }
        };
        let mut state = GatewayReadState::new();
        let result = read_messages(&mut socket, on_event, &mut state).await;
        let readiness = if state.is_ready() {
            GatewaySessionReadiness::Ready
        } else {
            GatewaySessionReadiness::NotReady
        };
        SessionOutcome { readiness, result }
    }

    async fn connect(&self) -> Result<MatadorSocket> {
        let request = self.connect_request()?;
        let connect = connect_async_with_config(request, Some(gateway_websocket_config()), false);
        let (socket, _) = tokio::time::timeout(CONNECT_TIMEOUT, connect)
            .await
            .map_err(|_| gateway_timeout_error("connect", CONNECT_TIMEOUT))??;
        Ok(socket)
    }

    fn connect_request(&self) -> Result<Request> {
        let url = gateway_url_for(&self.base_url, self.shard)?;
        let mut request = url.as_str().into_client_request()?;
        request
            .headers_mut()
            .insert("authorization", self.token.authorization()?);
        Ok(request)
    }
}

async fn read_messages<HandleEvent, EventFuture>(
    socket: &mut MatadorSocket,
    on_event: &mut HandleEvent,
    state: &mut GatewayReadState,
) -> Result<()>
where
    HandleEvent: FnMut(GatewayEvent) -> EventFuture,
    EventFuture: Future<Output = ()>,
{
    loop {
        let disposition = match next_socket_message(socket, state).await? {
            SocketRead::Ended => return Ok(()),
            SocketRead::PingSent => continue,
            SocketRead::Message(message) => handle_socket_message(message, on_event, state).await?,
        };
        if matches!(disposition, MessageDisposition::ConnectionClosed) {
            return Ok(());
        }
    }
}

async fn next_socket_message(
    socket: &mut MatadorSocket,
    state: &mut GatewayReadState,
) -> Result<SocketRead> {
    let read_timeout = state.read_timeout();
    if read_timeout.is_zero() {
        return Err(gateway_timeout_error("ready", READY_TIMEOUT));
    }
    match tokio::time::timeout(read_timeout, socket.next()).await {
        Ok(Some(message)) => {
            state.message_arrived();
            Ok(SocketRead::Message(message))
        }
        Ok(None) => Ok(SocketRead::Ended),
        Err(_) => send_keepalive_ping(socket, state).await,
    }
}

async fn send_keepalive_ping(
    socket: &mut MatadorSocket,
    state: &mut GatewayReadState,
) -> Result<SocketRead> {
    if !state.is_ready() {
        return Err(gateway_timeout_error("ready", READY_TIMEOUT));
    }
    if state.is_waiting_for_pong() {
        return Err(gateway_timeout_error("pong response", READ_TIMEOUT));
    }
    tracing::debug!("gateway read timed out; sending a ping");
    tokio::time::timeout(PING_WRITE_TIMEOUT, socket.send(Message::Ping(Bytes::new())))
        .await
        .map_err(|_| gateway_timeout_error("ping write", PING_WRITE_TIMEOUT))??;
    state.expect_pong();
    Ok(SocketRead::PingSent)
}

async fn handle_socket_message<HandleEvent, EventFuture>(
    message: std::result::Result<Message, WebSocketError>,
    on_event: &mut HandleEvent,
    state: &mut GatewayReadState,
) -> Result<MessageDisposition>
where
    HandleEvent: FnMut(GatewayEvent) -> EventFuture,
    EventFuture: Future<Output = ()>,
{
    match message {
        Ok(Message::Text(text)) => process_text_event(text.as_str(), on_event, state).await,
        Ok(Message::Close(frame)) => Ok(disposition_after_close(frame.as_ref())),
        Ok(Message::Binary(_))
        | Ok(Message::Ping(_))
        | Ok(Message::Pong(_))
        | Ok(Message::Frame(_)) => Ok(MessageDisposition::Continue),
        Err(WebSocketError::ConnectionClosed) => Ok(MessageDisposition::ConnectionClosed),
        Err(error) => Err(error.into()),
    }
}

async fn process_text_event<HandleEvent, EventFuture>(
    text: &str,
    on_event: &mut HandleEvent,
    state: &mut GatewayReadState,
) -> Result<MessageDisposition>
where
    HandleEvent: FnMut(GatewayEvent) -> EventFuture,
    EventFuture: Future<Output = ()>,
{
    let event = session_event(text)?;
    if matches!(event, GatewayEvent::Ready(_)) {
        state.mark_ready();
    }
    if state.is_ready() && !matches!(event, GatewayEvent::Ignored) {
        on_event(event).await;
    }
    Ok(MessageDisposition::Continue)
}

fn disposition_after_close(frame: Option<&CloseFrame>) -> MessageDisposition {
    log_close_frame(frame);
    MessageDisposition::ConnectionClosed
}

fn log_close_frame(frame: Option<&CloseFrame>) {
    tracing::info!(
        close_code = ?frame.map(|close| close.code),
        reason_bytes = frame.map(|close| close.reason.len()).unwrap_or(0),
        "gateway closed the connection"
    );
}

fn log_session_result(result: &Result<()>, reconnect: &ReconnectState) {
    match result {
        Ok(()) => tracing::warn!(
            consecutive_failures = reconnect.consecutive_failures(),
            "gateway connection closed; reconnecting"
        ),
        Err(error) => tracing::warn!(
            error = %error,
            delay_ms = reconnect.delay().as_millis(),
            consecutive_failures = reconnect.consecutive_failures(),
            "gateway connection failed; reconnecting"
        ),
    }
}

fn gateway_websocket_config() -> WebSocketConfig {
    WebSocketConfig::default()
        .max_message_size(Some(MAX_GATEWAY_MESSAGE_BYTES))
        .max_frame_size(Some(MAX_GATEWAY_FRAME_BYTES))
        .max_write_buffer_size(MAX_GATEWAY_WRITE_BUFFER_BYTES)
}

fn gateway_url_for(base_url: &Url, shard: Option<GatewayShard>) -> Result<Url> {
    validate_origin(base_url).map_err(QuesadillaError::InvalidOrigin)?;
    let scheme = if base_url.scheme() == "https" {
        "wss"
    } else {
        "ws"
    };
    let mut url = base_url.clone();
    url.set_scheme(scheme).map_err(|_| {
        QuesadillaError::GatewayConfiguration("cannot use the WebSocket scheme".to_owned())
    })?;
    url.set_path("/api/v1/gateway");
    if let Some(shard) = shard {
        url.set_query(Some(&format!("shard={shard}")));
    }
    Ok(url)
}

fn gateway_timeout_error(operation: &'static str, timeout: Duration) -> QuesadillaError {
    QuesadillaError::GatewayTimeout {
        operation,
        timeout_ms: timeout.as_millis(),
    }
}

fn is_permanent_failure(error: &QuesadillaError) -> bool {
    match error {
        QuesadillaError::GatewayHandshake { status } => {
            (300..500).contains(status) && !matches!(status, 408 | 429)
        }
        QuesadillaError::GatewayConfiguration(_)
        | QuesadillaError::InvalidOrigin(_)
        | QuesadillaError::InvalidBotToken => true,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use std::net::SocketAddr;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    use tokio::net::TcpListener;
    use tokio_tungstenite::accept_async;

    use super::*;

    #[test]
    fn gateway_url_uses_websocket_tls_scheme() {
        let base_url = Url::parse("https://matador.chat").expect("valid URL");
        let gateway = gateway_url_for(&base_url, None).expect("valid gateway URL");
        assert_eq!(gateway.as_str(), "wss://matador.chat/api/v1/gateway");
    }

    #[test]
    fn gateway_url_includes_the_configured_zero_based_shard_pair() {
        let base_url = Url::parse("https://matador.chat").expect("valid URL");
        let shard = GatewayShard::new(0, 4).expect("valid shard");
        let gateway = gateway_url_for(&base_url, Some(shard)).expect("valid gateway URL");

        assert_eq!(
            gateway.as_str(),
            "wss://matador.chat/api/v1/gateway?shard=0,4"
        );
    }

    #[test]
    fn gateway_messages_have_explicit_size_ceilings() {
        let config = gateway_websocket_config();

        assert_eq!(config.max_message_size, Some(MAX_GATEWAY_MESSAGE_BYTES));
        assert_eq!(config.max_frame_size, Some(MAX_GATEWAY_FRAME_BYTES));
        assert_eq!(config.max_write_buffer_size, MAX_GATEWAY_WRITE_BUFFER_BYTES);
    }

    #[tokio::test]
    async fn ready_events_reach_the_owned_handler() {
        let (listener, address) = local_listener().await;
        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.expect("accepted connection");
            let mut socket = accept_async(stream).await.expect("WebSocket accepted");
            socket
                .send(Message::text(r#"{"t":"READY","d":{"servers":[]}}"#))
                .await
                .expect("READY sent");
            socket.close(None).await.expect("close sent");
        });
        let seen_ready = Arc::new(AtomicUsize::new(0));
        let outcome =
            receive_with_ready_counter(gateway_for(address), Arc::clone(&seen_ready)).await;
        server.await.expect("server task finished");

        assert_eq!(outcome.readiness, GatewaySessionReadiness::Ready);
        assert!(outcome.result.is_ok());
        assert_eq!(seen_ready.load(Ordering::SeqCst), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn missing_ready_times_out_the_gateway_session() {
        let (listener, address) = local_listener().await;
        let connected = Arc::new(AtomicBool::new(false));
        let server = spawn_silent_server(listener, Arc::clone(&connected));
        let session = spawn_ignoring_session(address);
        wait_for_connection(&connected).await;
        tokio::time::advance(READY_TIMEOUT + Duration::from_secs(1)).await;

        let outcome = session.await.expect("session task finished");
        server.abort();
        assert_ready_timeout(&outcome);
    }

    fn spawn_ignoring_session(address: SocketAddr) -> tokio::task::JoinHandle<SessionOutcome> {
        tokio::spawn(async move {
            let mut ignore_events = |_| async {};
            gateway_for(address)
                .receive_events(&mut ignore_events)
                .await
        })
    }

    fn assert_ready_timeout(outcome: &SessionOutcome) {
        assert_eq!(outcome.readiness, GatewaySessionReadiness::NotReady);
        assert!(matches!(
            outcome.result,
            Err(QuesadillaError::GatewayTimeout {
                operation: "ready",
                ..
            })
        ));
    }

    async fn receive_with_ready_counter(
        gateway: MatadorGateway,
        seen_ready: Arc<AtomicUsize>,
    ) -> SessionOutcome {
        let mut count_ready = move |event: GatewayEvent| {
            let seen_ready = Arc::clone(&seen_ready);
            async move {
                if matches!(event, GatewayEvent::Ready(_)) {
                    seen_ready.fetch_add(1, Ordering::SeqCst);
                }
            }
        };
        gateway.receive_events(&mut count_ready).await
    }

    fn spawn_silent_server(
        listener: TcpListener,
        connected: Arc<AtomicBool>,
    ) -> tokio::task::JoinHandle<()> {
        tokio::spawn(async move {
            let (stream, _) = listener.accept().await.expect("accepted connection");
            let _socket = accept_async(stream).await.expect("WebSocket accepted");
            connected.store(true, Ordering::SeqCst);
            std::future::pending::<()>().await;
        })
    }

    async fn wait_for_connection(connected: &AtomicBool) {
        while !connected.load(Ordering::SeqCst) {
            tokio::task::yield_now().await;
        }
    }

    async fn local_listener() -> (TcpListener, SocketAddr) {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("listener bound");
        let address = listener.local_addr().expect("listener address");
        (listener, address)
    }

    fn gateway_for(address: SocketAddr) -> MatadorGateway {
        let url = Url::parse(&format!("http://{address}")).expect("valid local URL");
        let token = BotToken::parse("test-token").expect("valid token");
        MatadorGateway::new(url, Arc::new(token), None)
    }
}
