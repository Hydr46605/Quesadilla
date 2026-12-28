use std::sync::Arc;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use quesadilla::app::bot::Bot;
use quesadilla::app::commands::{self, Announcers};
use quesadilla::error::QuesadillaError;
use quesadilla::matador::gateway::MatadorGateway;
use quesadilla::matador::token::BotToken;
use reqwest::Url;
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio::time::timeout;
use tokio_tungstenite::accept_async;
use tokio_tungstenite::tungstenite::Message;
use wiremock::matchers::{body_json, body_partial_json, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

mod contract_fixtures;
use contract_fixtures::contract_client;

const TIMEOUT: Duration = Duration::from_secs(5);

#[tokio::test]
async fn announcement_survives_reconnect_without_reregistering_or_crossing_servers() {
    let server = MockServer::start().await;
    let catalog = commands::configured_catalog(
        Default::default(),
        Announcers::parse("10:20,11:20").unwrap(),
    );
    mount_catalog(&server, json!(catalog.definitions())).await;
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let bot = local_bot(&server, &listener).with_commands(catalog);
    let scenario = async {
        let mut socket = ready_session(&listener).await;
        let open = announcement("1", "chat", "announce");
        exchange(
            &server,
            &mut socket,
            (open, json!({"form":{"id":"announce-draft:1"}})),
        )
        .await;
        let mut submit = announcement("2", "form", "announce-draft:1");
        submit["options"] =
            json!([{"id":"title","value":"Opening"}, {"id":"body","value":"At noon"}]);
        exchange(
            &server,
            &mut socket,
            (
                submit,
                json!({"private":true,"cards":[{"title":"Opening"}]}),
            ),
        )
        .await;
        socket.close(None).await.unwrap();
        confirm_after_reconnect(&server, &listener).await;
        Ok(())
    };
    timeout(Duration::from_secs(10), bot.run_until(scenario))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(server.received_requests().await.unwrap().len(), 6);
}

async fn confirm_after_reconnect(server: &MockServer, listener: &TcpListener) {
    let mut socket = ready_session(listener).await;
    let mut wrong_server = announcement("3", "button", "announce-post:2");
    wrong_server["server_id"] = json!("11");
    exchange(server, &mut socket, (wrong_server, json!({"private":true}))).await;
    let post = announcement("4", "button", "announce-post:2");
    let public = json!({"content":"Announcement","previews":false,
        "cards":[{"title":"Opening","text":"At noon","color":"#2964be"}]});
    exchange(server, &mut socket, (post, public)).await;
}

type TestSocket = tokio_tungstenite::WebSocketStream<tokio::net::TcpStream>;

async fn ready_session(listener: &TcpListener) -> TestSocket {
    let (stream, _) = listener.accept().await.unwrap();
    let mut socket = accept_async(stream).await.unwrap();
    socket
        .send(Message::text(
            r#"{"t":"READY","d":{"servers":[{"id":"10"},{"id":"11"}]}}"#,
        ))
        .await
        .unwrap();
    socket
}

fn announcement(id: &str, kind: &str, name: &str) -> Value {
    json!({"id":id,"kind":kind,"name":name,"token":"fixture",
        "server_id":"10","channel":{"id":"30"},"person":{"id":"20"}})
}

async fn exchange(server: &MockServer, socket: &mut TestSocket, (event, expected): (Value, Value)) {
    let id = event["id"].as_str().unwrap();
    let answer = Mock::given(method("POST"))
        .and(path(format!("/api/v1/interactions/{id}/fixture")))
        .and(body_partial_json(expected))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount_as_scoped(server)
        .await;
    let frame = json!({"t":"INTERACTION","d":event});
    socket.send(Message::text(frame.to_string())).await.unwrap();
    answer.wait_until_satisfied().await;
}

#[tokio::test]
async fn probe_checks_identity_once_and_never_replaces_commands() {
    for status in [200, 401, 429] {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/v1/bot"))
            .respond_with(ResponseTemplate::new(status).set_body_json(json!({"id":"123"})))
            .expect(1)
            .mount(&server)
            .await;
        let client = contract_client(&server);
        assert_eq!(client.probe_identity().await.is_ok(), status == 200);
        assert_eq!(server.received_requests().await.unwrap().len(), 1);
    }
}

#[tokio::test]
async fn probe_ignores_interactions_and_disconnects_on_ready() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let gateway = local_gateway(&listener);
    let peer = async {
        let (stream, _) = listener.accept().await.unwrap();
        let mut socket = accept_async(stream).await.unwrap();
        socket.send(Message::text(r#"{"t":"INTERACTION","d":{"id":"2","token":"fixture","kind":"chat","name":"ping"}}"#)).await.unwrap();
        socket
            .send(Message::text(r#"{"t":"READY","d":{"servers":[]}}"#))
            .await
            .unwrap();
        assert!(matches!(socket.next().await, Some(Ok(Message::Close(_)))));
    };
    let (result, ()) = timeout(TIMEOUT, async { tokio::join!(gateway.probe_ready(), peer) })
        .await
        .unwrap();
    result.unwrap();
}

#[tokio::test]
async fn probe_does_not_reconnect_after_an_early_close() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let gateway = local_gateway(&listener);
    let peer = async {
        let (stream, _) = listener.accept().await.unwrap();
        accept_async(stream)
            .await
            .unwrap()
            .close(None)
            .await
            .unwrap();
    };
    let (result, ()) = timeout(TIMEOUT, async { tokio::join!(gateway.probe_ready(), peer) })
        .await
        .unwrap();
    assert!(matches!(
        result,
        Err(QuesadillaError::GatewayClosedBeforeReady)
    ));
}

#[tokio::test]
async fn only_valid_commands_after_ready_reach_the_answer_endpoint() {
    let server = MockServer::start().await;
    mount_catalog(&server, json!(commands::definitions())).await;
    let answer = Mock::given(method("POST"))
        .and(path("/api/v1/interactions/2/fixture"))
        .and(body_json(json!({"content":"Pong."})))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount_as_scoped(&server)
        .await;
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let bot = local_bot(&server, &listener);
    let shutdown = async {
        answer.wait_until_satisfied().await;
        Ok(())
    };
    let run = async { tokio::join!(bot.run_until(shutdown), send_gateway_events(listener)) };
    let (result, ()) = timeout(TIMEOUT, run).await.expect("bot did not drain");
    result.expect("clean shutdown");
    assert_eq!(server.received_requests().await.unwrap().len(), 3);
}

async fn mount_catalog(server: &MockServer, definitions: Value) {
    Mock::given(method("GET"))
        .and(path("/api/v1/bot"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"id":"123"})))
        .expect(1)
        .mount(server)
        .await;
    Mock::given(method("PUT"))
        .and(path("/api/v1/apps/123/commands"))
        .and(body_json(definitions))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(server)
        .await;
}

fn local_bot(server: &MockServer, listener: &TcpListener) -> Bot {
    Bot::new(
        contract_client(server),
        local_gateway(listener),
        Default::default(),
    )
}

fn local_gateway(listener: &TcpListener) -> MatadorGateway {
    let url = Url::parse(&format!("http://{}", listener.local_addr().unwrap())).unwrap();
    let token = Arc::new(BotToken::parse("fixture").unwrap());
    MatadorGateway::new(url, token, None)
}

async fn send_gateway_events(listener: TcpListener) {
    let (stream, _) = listener.accept().await.unwrap();
    let mut socket = accept_async(stream).await.unwrap();
    for event in [
        r#"{"t":"INTERACTION","d":{"id":"1","token":"fixture","kind":"chat","name":"ping"}}"#,
        r#"{"t":"READY","d":{"servers":[{"id":"30"}]}}"#,
        r#"{"t":"INTERACTION","d":{"id":"bad"}}"#,
        r#"{"t":"INTERACTION","d":{"id":"2","token":"fixture","kind":"chat","name":"ping"}}"#,
    ] {
        socket.send(Message::text(event)).await.unwrap();
    }
    let _closed = socket.next().await;
}

#[tokio::test]
async fn gateway_denial_is_terminal_and_does_not_echo_the_handshake() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/v1/gateway"))
        .respond_with(ResponseTemplate::new(403).insert_header("x-error", "private-marker"))
        .expect(1)
        .mount(&server)
        .await;
    let url = Url::parse(&server.uri()).unwrap();
    let token = Arc::new(BotToken::parse("fixture").unwrap());
    let gateway = MatadorGateway::new(url, token, None);
    let error = timeout(TIMEOUT, gateway.listen(|_| async {}))
        .await
        .unwrap()
        .unwrap_err();
    assert!(matches!(
        error,
        QuesadillaError::GatewayHandshake { status: 403 }
    ));
    assert!(!format!("{error} {error:?}").contains("private-marker"));
}

#[tokio::test]
async fn cancellation_before_startup_prevents_command_replacement() {
    let server = MockServer::start().await;
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    local_bot(&server, &listener)
        .run_until(async { Ok(()) })
        .await
        .unwrap();
    assert!(server.received_requests().await.unwrap().is_empty());
}
