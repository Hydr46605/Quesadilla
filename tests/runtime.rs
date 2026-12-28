use std::sync::Arc;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use quesadilla::app::bot::Bot;
use quesadilla::app::commands;
use quesadilla::error::QuesadillaError;
use quesadilla::matador::gateway::MatadorGateway;
use quesadilla::matador::token::BotToken;
use reqwest::Url;
use serde_json::json;
use tokio::net::TcpListener;
use tokio::time::timeout;
use tokio_tungstenite::accept_async;
use tokio_tungstenite::tungstenite::Message;
use wiremock::matchers::{body_json, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

mod contract_fixtures;
use contract_fixtures::contract_client;

const TIMEOUT: Duration = Duration::from_secs(5);

#[tokio::test]
async fn only_valid_commands_after_ready_reach_the_answer_endpoint() {
    let server = MockServer::start().await;
    mount_registration(&server).await;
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

async fn mount_registration(server: &MockServer) {
    Mock::given(method("GET"))
        .and(path("/api/v1/bot"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"id":"123"})))
        .expect(1)
        .mount(server)
        .await;
    Mock::given(method("PUT"))
        .and(path("/api/v1/apps/123/commands"))
        .and(body_json(commands::definitions()))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(server)
        .await;
}

fn local_bot(server: &MockServer, listener: &TcpListener) -> Bot {
    let url = Url::parse(&format!("http://{}", listener.local_addr().unwrap())).unwrap();
    let token = Arc::new(BotToken::parse("fixture").unwrap());
    let gateway = MatadorGateway::new(url, token, None);
    Bot::new(contract_client(server), gateway, Default::default())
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
