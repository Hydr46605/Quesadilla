use std::sync::Arc;

use quesadilla::error::QuesadillaError;
use quesadilla::matador::client::MatadorClient;
use quesadilla::matador::commands::CommandDefinition;
use quesadilla::matador::ids::MatadorId;
use quesadilla::matador::interactions::{InteractionResponse, InteractionToken};
use quesadilla::matador::token::BotToken;
use reqwest::Url;
use serde_json::json;
use wiremock::matchers::{body_json, header, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

mod contract_fixtures;
use contract_fixtures::{contract_client, json_error, json_response, matador_id, server_id};

#[test]
fn direct_client_construction_also_checks_the_origin() {
    let credential = Arc::new(BotToken::parse("fixture").unwrap());
    for source in [
        "http://example.org",
        "https://user@example.org",
        "https://example.org/?x",
    ] {
        let client = MatadorClient::new(Url::parse(source).unwrap(), credential.clone());
        assert!(matches!(client, Err(QuesadillaError::InvalidOrigin(_))));
    }
}

#[tokio::test]
async fn interaction_diagnostics_discard_reflected_paths_and_credentials() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(json_error(
            400,
            "path-marker",
            "/interactions/123/path%2Dmarker",
        ))
        .expect(1)
        .mount(&server)
        .await;
    let token = InteractionToken::parse("path-marker").unwrap();
    let error = answer_ping(&contract_client(&server), &matador_id("123"), &token)
        .await
        .unwrap_err();
    assert!(!format!("{error} {error:?}").contains("marker"));
    assert_eq!(into_matador_api_error(error).status, 400);
}

#[tokio::test]
async fn bot_credentials_and_raw_error_pages_never_reach_diagnostics() {
    for response in [
        json_error(403, "contract-token", "Bot contract-token"),
        ResponseTemplate::new(502).set_body_string("contract-token"),
    ] {
        let server = MockServer::start().await;
        mount_get_response(&server, "/api/v1/bot", response, 1).await;
        let error = bot_application_error(&server).await;
        assert!(!format!("{error} {error:?}").contains("contract-token"));
    }
}

#[tokio::test]
async fn bot_application_sends_the_bot_authorization_header() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/v1/bot"))
        .and(header("authorization", "Bot contract-token"))
        .respond_with(json_response(200, json!({ "id": "123" })))
        .expect(1)
        .mount(&server)
        .await;

    let application = contract_client(&server)
        .fetch_bot_application()
        .await
        .expect("application response");

    assert_eq!(application.id.as_str(), "123");
}

#[tokio::test]
async fn replace_commands_sends_the_complete_list_to_one_explicit_server() {
    let server = MockServer::start().await;
    mount_replace_commands_expectation(&server).await;
    let application_id = matador_id("123");
    let server_id = server_id("456");
    let commands = [CommandDefinition::chat(
        "ping",
        "Check whether Quesadilla is answering",
    )];

    contract_client(&server)
        .replace_commands(&application_id, &commands, Some(&server_id))
        .await
        .expect("commands replaced");
}

#[tokio::test]
async fn interaction_answers_encode_the_interaction_token() {
    let server = MockServer::start().await;
    mount_encoded_interaction_answer(&server).await;
    let interaction_id = matador_id("123");
    let token = InteractionToken::parse("token with/slash").expect("valid token");

    answer_ping(&contract_client(&server), &interaction_id, &token)
        .await
        .expect("interaction answered");
}

#[tokio::test]
async fn interaction_answers_do_not_retry_rate_limits_outside_the_five_second_window() {
    let server = MockServer::start().await;
    mount_rate_limited_interaction(&server).await;
    let interaction_id = matador_id("123");
    let token = InteractionToken::parse("interaction-token").expect("valid token");

    let error = answer_ping(&contract_client(&server), &interaction_id, &token)
        .await
        .expect_err("rate-limited interaction answer fails within its deadline");
    assert!(!format!("{error}").contains("interaction-token"));
    let api_error = into_matador_api_error(error);

    assert_eq!(api_error.status, 429);
}

#[tokio::test]
async fn redirects_are_not_followed_with_bot_credentials() {
    let server = MockServer::start().await;
    mount_get_response(
        &server,
        "/api/v1/redirect-target",
        json_response(200, json!({ "id": "123" })),
        0,
    )
    .await;
    mount_get_response(&server, "/api/v1/bot", redirect_response(), 1).await;

    let error = bot_application_error(&server).await;
    let api_error = into_matador_api_error(error);

    assert_eq!(api_error.status, 302);
}

#[tokio::test]
async fn api_errors_keep_status_code_and_matador_code() {
    let server = MockServer::start().await;
    let response = json_error(403, "forbidden", "The bot cannot use this route");
    mount_get_response(&server, "/api/v1/bot", response, 1).await;

    let error = bot_application_error(&server).await;
    let api_error = into_matador_api_error(error);

    assert_eq!(api_error.status, 403);
    assert_eq!(api_error.code, "forbidden");
    assert_eq!(api_error.message, "The bot cannot use this route");
    assert_eq!(api_error.route, "/bot");
}

#[tokio::test]
async fn api_error_messages_are_sanitized() {
    let server = MockServer::start().await;
    let response = json_error(403, "forbidden", "first line\nforged second line");
    mount_get_response(&server, "/api/v1/bot", response, 1).await;

    let error = bot_application_error(&server).await;
    let api_error = into_matador_api_error(error);

    assert_eq!(api_error.message, "first line forged second line");
}

#[tokio::test]
async fn response_bodies_have_a_size_ceiling() {
    let server = MockServer::start().await;
    let response = ResponseTemplate::new(200).set_body_bytes(vec![b'x'; 1024 * 1024 + 1]);
    mount_get_response(&server, "/api/v1/bot", response, 1).await;

    let error = bot_application_error(&server).await;

    assert!(matches!(
        error,
        QuesadillaError::ResponseBodyTooLarge { .. }
    ));
}

async fn mount_replace_commands_expectation(server: &MockServer) {
    Mock::given(method("PUT"))
        .and(path("/api/v1/apps/123/commands"))
        .and(query_param("server", "456"))
        .and(header("authorization", "Bot contract-token"))
        .and(body_json(json!([
            { "name": "ping", "about": "Check whether Quesadilla is answering" }
        ])))
        .respond_with(json_response(200, json!([])))
        .expect(1)
        .mount(server)
        .await;
}

async fn mount_encoded_interaction_answer(server: &MockServer) {
    Mock::given(method("POST"))
        .and(path("/api/v1/interactions/123/token%20with%2Fslash"))
        .and(header("authorization", "Bot contract-token"))
        .and(body_json(json!({ "content": "Pong." })))
        .respond_with(json_response(200, json!({})))
        .expect(1)
        .mount(server)
        .await;
}

async fn mount_rate_limited_interaction(server: &MockServer) {
    Mock::given(method("POST"))
        .and(path("/api/v1/interactions/123/interaction-token"))
        .respond_with(json_error(429, "slow_down", "Slow down"))
        .expect(1)
        .mount(server)
        .await;
}

// 4 parameters: server, route, response, and expected call count are the complete mock contract.
async fn mount_get_response(
    server: &MockServer,
    route: &str,
    response: ResponseTemplate,
    expected: u64,
) {
    Mock::given(method("GET"))
        .and(path(route))
        .respond_with(response)
        .expect(expected)
        .mount(server)
        .await;
}

async fn answer_ping(
    client: &MatadorClient,
    interaction_id: &MatadorId,
    token: &InteractionToken,
) -> std::result::Result<(), QuesadillaError> {
    client
        .answer_interaction(
            interaction_id,
            token,
            &InteractionResponse::public_message("Pong."),
        )
        .await
}

async fn bot_application_error(server: &MockServer) -> QuesadillaError {
    contract_client(server)
        .fetch_bot_application()
        .await
        .expect_err("request must fail")
}

struct MatadorApiErrorParts {
    status: u16,
    code: String,
    message: String,
    route: &'static str,
}

fn into_matador_api_error(error: QuesadillaError) -> MatadorApiErrorParts {
    let QuesadillaError::MatadorApi {
        status,
        code,
        message,
        route,
        ..
    } = error
    else {
        panic!("expected a Matador API error");
    };
    MatadorApiErrorParts {
        status,
        code,
        message,
        route,
    }
}

fn redirect_response() -> ResponseTemplate {
    ResponseTemplate::new(302).insert_header("location", "/api/v1/redirect-target")
}
