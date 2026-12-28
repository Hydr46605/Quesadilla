use std::sync::Arc;

use quesadilla::matador::client::MatadorClient;
use quesadilla::matador::ids::MatadorId;
use quesadilla::matador::token::BotToken;
use reqwest::Url;
use wiremock::{MockServer, ResponseTemplate};

pub fn contract_client(server: &MockServer) -> MatadorClient {
    MatadorClient::new(
        Url::parse(&server.uri()).expect("valid mock server URL"),
        Arc::new(BotToken::parse("contract-token").expect("valid token")),
    )
    .expect("valid client")
}

pub fn matador_id(value: &str) -> MatadorId {
    MatadorId::parse(value).expect("valid id")
}

pub fn json_response(status: u16, body: serde_json::Value) -> ResponseTemplate {
    ResponseTemplate::new(status).set_body_json(body)
}
