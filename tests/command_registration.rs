use quesadilla::app::command_registration::{CommandRegistration, register_commands};
use serde_json::json;
use torero::Client;
use torero::commands::Command;
use torero::{Error, Result};
use wiremock::matchers::{body_json, method, path, query_param, query_param_is_missing};
use wiremock::{Mock, MockServer, ResponseTemplate};

mod contract_fixtures;
use contract_fixtures::{contract_client, json_error, json_response, server_id};

#[tokio::test]
async fn an_empty_router_can_neither_replace_nor_prune_commands() {
    let server = MockServer::start().await;
    let client = contract_client(&server);
    let result = register_commands(&client, &[], &pruning_registration()).await;
    assert!(matches!(result, Err(Error::EmptyCatalog)));
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn global_registration_omits_the_server_query_and_does_not_prune_by_default() {
    let server = MockServer::start().await;
    mount_bot_application(&server).await;
    mount_replace_commands(&server, false).await;

    register_ping_commands(&contract_client(&server), &CommandRegistration::default())
        .await
        .expect("global registration succeeds");
}

#[tokio::test]
async fn server_registration_uses_the_explicit_server_scope() {
    let server = MockServer::start().await;
    mount_bot_application(&server).await;
    mount_replace_commands(&server, true).await;

    register_ping_commands(
        &contract_client(&server),
        &CommandRegistration::Server(server_id("456")),
    )
    .await
    .expect("server registration succeeds");
}

#[tokio::test]
async fn pruning_deletes_only_server_scoped_rows() {
    let server = MockServer::start().await;
    mount_pruning_scenario(&server, ResponseTemplate::new(204)).await;

    register_ping_commands(&contract_client(&server), &pruning_registration())
        .await
        .expect("global registration with pruning succeeds");
}

#[tokio::test]
async fn pruning_fails_visibly_when_a_delete_fails() {
    let server = MockServer::start().await;
    mount_pruning_scenario(&server, json_error(500, "server_error", "Delete failed")).await;

    let error = register_ping_commands(&contract_client(&server), &pruning_registration())
        .await
        .expect_err("delete failure stops registration");

    assert!(matches!(error, Error::MatadorApi { status: 500, .. }));
}

#[tokio::test]
async fn registered_command_rows_parse_nullable_server_ids() {
    let server = MockServer::start().await;
    mount_command_rows(&server).await;

    let rows = contract_client(&server)
        .fetch_commands(&contract_fixtures::matador_id("123"))
        .await
        .expect("command rows parse");

    assert_eq!(rows.len(), 2);
    assert_eq!(
        rows[0].server_id.as_ref().map(|id| id.as_str()),
        Some("456")
    );
    assert!(rows[1].server_id.is_none());
}

async fn mount_pruning_scenario(server: &MockServer, delete_response: ResponseTemplate) {
    mount_bot_application(server).await;
    mount_replace_commands(server, false).await;
    mount_command_rows(server).await;
    mount_delete_response(server, "111", delete_response).await;
}

async fn mount_bot_application(server: &MockServer) {
    Mock::given(method("GET"))
        .and(path("/api/v1/bot"))
        .respond_with(json_response(200, json!({ "id": "123" })))
        .expect(1)
        .mount(server)
        .await;
}

async fn mount_replace_commands(server: &MockServer, server_scoped: bool) {
    if server_scoped {
        replace_commands_expectation()
            .and(query_param("server", "456"))
            .respond_with(json_response(200, json!([])))
            .expect(1)
            .mount(server)
            .await;
    } else {
        replace_commands_expectation()
            .and(query_param_is_missing("server"))
            .respond_with(json_response(200, json!([])))
            .expect(1)
            .mount(server)
            .await;
    }
}

fn replace_commands_expectation() -> wiremock::MockBuilder {
    Mock::given(method("PUT"))
        .and(path("/api/v1/apps/123/commands"))
        .and(body_json(json!([
            { "name": "ping", "about": "Check whether Quesadilla is answering" }
        ])))
}

async fn mount_command_rows(server: &MockServer) {
    Mock::given(method("GET"))
        .and(path("/api/v1/apps/123/commands"))
        .respond_with(json_response(
            200,
            json!([
                { "id": "111", "server_id": "456", "name": "ping" },
                { "id": "789", "server_id": null, "name": "ping" }
            ]),
        ))
        .expect(1)
        .mount(server)
        .await;
}

async fn mount_delete_response(server: &MockServer, command_id: &str, response: ResponseTemplate) {
    Mock::given(method("DELETE"))
        .and(path(format!("/api/v1/apps/123/commands/{command_id}")))
        .respond_with(response)
        .expect(1)
        .mount(server)
        .await;
}

fn pruning_registration() -> CommandRegistration {
    CommandRegistration::Global {
        prune_server_scoped_commands: true,
    }
}

async fn register_ping_commands(client: &Client, registration: &CommandRegistration) -> Result<()> {
    register_commands(client, &command_definitions(), registration).await
}

fn command_definitions() -> Vec<Command> {
    vec![Command::chat(
        "ping",
        "Check whether Quesadilla is answering",
    )]
}
