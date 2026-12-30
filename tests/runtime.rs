use std::future::Future;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use quesadilla::app::bot::{Startup, run_until};
use quesadilla::app::commands::{self, Announcers};
use quesadilla::config::{AppConfig, EnvironmentValues};
use quesadilla::error::{QuesadillaError, Result};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, copy_bidirectional};
use tokio::net::TcpListener;
use tokio::net::TcpStream;
use tokio::task::JoinSet;
use tokio::time::timeout;
use tokio_tungstenite::accept_async;
use tokio_tungstenite::tungstenite::Message;
use torero::commands::PermissionMask as Mask;
use torero::{BotToken, Error, Gateway, Router, Url};
use wiremock::matchers::{body_partial_json, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

mod contract_fixtures;
#[path = "scenarios/guard.rs"]
mod guard;
#[path = "scenarios/onboarding.rs"]
mod onboarding;
use contract_fixtures::contract_client;

const TIMEOUT: Duration = Duration::from_secs(5);

async fn remove_fixture(file: &str) {
    // On Windows SQLx's SQLite worker may still be releasing its handle after pool drop.
    for _ in 0..50 {
        match std::fs::remove_file(file) {
            Ok(()) => return,
            Err(e) if cfg!(windows) && e.raw_os_error() == Some(32) => {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            Err(e) => panic!("fixture cleanup failed: {e}"),
        }
    }
    panic!("SQLite fixture is still open");
}

#[tokio::test]
async fn announcement_survives_reconnect_without_reregistering_or_crossing_servers() {
    let server = MockServer::start().await;
    let router = commands::router(
        Default::default(),
        Announcers::parse("10:20,11:20").unwrap(),
    )
    .unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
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
    let run = run_local(&server, &listener, router, scenario);
    timeout(Duration::from_secs(10), run)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(server.received_requests().await.unwrap().len(), 4);
}

async fn confirm_after_reconnect(server: &MockServer, listener: &TcpListener) {
    let mut socket = ready_session(listener).await;
    let mut wrong_server = announcement("3", "button", "announce-post:2");
    wrong_server["server_id"] = json!("11");
    exchange(server, &mut socket, (wrong_server, json!({"private":true}))).await;
    let post = announcement("4", "button", "announce-post:2");
    let public = json!({"content":"Announcement","previews":false,
        "cards":[{"title":"Opening","text":"At noon"}]});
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
    assert!(matches!(result, Err(Error::GatewayClosedBeforeReady)));
}

#[tokio::test]
async fn only_valid_commands_after_ready_reach_the_answer_endpoint() {
    let server = MockServer::start().await;
    let router = commands::router(Default::default(), Default::default()).unwrap();
    let answer = Mock::given(method("POST"))
        .and(path("/api/v1/interactions/2/fixture"))
        .and(body_partial_json(
            json!({"cards":[{"title":"Pong! Right on time."}],
            "buttons":[{"id":"ping-refresh","label":"Refresh"}]}),
        ))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount_as_scoped(&server)
        .await;
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let shutdown = async {
        answer.wait_until_satisfied().await;
        Ok(())
    };
    let run = async {
        tokio::join!(
            run_local(&server, &listener, router, shutdown),
            send_gateway_events(&listener)
        )
    };
    let (result, ()) = timeout(TIMEOUT, run).await.expect("bot did not drain");
    result.expect("clean shutdown");
    assert_eq!(server.received_requests().await.unwrap().len(), 1);
}

fn local_config(origin: &str) -> AppConfig {
    AppConfig::parse(EnvironmentValues {
        token: Some("fixture"),
        base_url: Some(origin),
        ..Default::default()
    })
    .unwrap()
}

// Torero uses one origin for both transports. Forward the upgrade to the
// loopback peer and leave the REST requests to wiremock.
async fn run_local(
    server: &MockServer,
    gateway: &TcpListener,
    router: Router,
    shutdown: impl Future<Output = Result<()>>,
) -> Result<()> {
    run_with_settings(server, gateway, router, shutdown, None).await
}

async fn run_with_settings(
    server: &MockServer,
    gateway: &TcpListener,
    router: impl Into<Option<Router>>,
    shutdown: impl Future<Output = Result<()>>,
    settings: Option<(&str, &str)>,
) -> Result<()> {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let config = AppConfig::parse(EnvironmentValues {
        token: Some("fixture"),
        base_url: Some(&format!("http://{}", listener.local_addr().unwrap())),
        config_admins: settings.map(|(admins, _)| admins),
        database_url: settings.map(|(_, database)| database),
        ..Default::default()
    })
    .unwrap();
    let router = match router.into() {
        Some(router) => router,
        None => commands::configured(&config, Default::default())?,
    };
    let bot = run_until(config, router, Startup::ListenOnly, shutdown);
    tokio::pin!(bot);
    let mut connections = JoinSet::new();
    loop {
        tokio::select! {
            result = &mut bot => return result,
            accepted = listener.accept() => {
                let mut stream = BufReader::new(accepted.unwrap().0);
                let http = *server.address();
                let ws = gateway.local_addr().unwrap();
                connections.spawn(async move {
                    let mut line = String::new();
                    stream.read_line(&mut line).await.unwrap();
                    let target = if line.starts_with("GET /api/v1/gateway ") {ws} else {http};
                    let mut upstream = TcpStream::connect(target).await.unwrap();
                    upstream.write_all(line.as_bytes()).await.unwrap();
                    upstream.write_all(stream.buffer()).await.unwrap();
                    let _closed = copy_bidirectional(&mut stream.into_inner(), &mut upstream).await;
                });
            }
            Some(result) = connections.join_next() => result.unwrap(),
        }
    }
}

#[tokio::test]
async fn greeting_survives_restart_without_replaying_ready_or_duplicate_joins() {
    let server = MockServer::start().await;
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let file = format!(
        "greetings-{}-{}.sqlite3",
        std::process::id(),
        listener.local_addr().unwrap().port()
    );
    let url = format!("sqlite://{file}?mode=rwc");
    assert!(!std::path::Path::new(&file).exists());
    let configure = async {
        let mut socket = ready_session(&listener).await;
        for (id, kind, action, expected) in [
            (
                "1",
                "chat",
                "config",
                json!({"cards":[{"title":"Server settings"}]}),
            ),
            (
                "2",
                "button",
                "cfg:welcome:1",
                json!({"cards":[{"title":"You're in!"}]}),
            ),
            (
                "3",
                "button",
                "cfg:save:2",
                json!({"private":true,"update":true}),
            ),
        ] {
            exchange(
                &server,
                &mut socket,
                (announcement(id, kind, action), expected),
            )
            .await;
        }
        Ok(())
    };
    let router = commands::router(Default::default(), Default::default()).unwrap();
    timeout(
        TIMEOUT,
        run_with_settings(
            &server,
            &listener,
            router.clone(),
            configure,
            Some(("10:20", &url)),
        ),
    )
    .await
    .unwrap()
    .unwrap();
    let post = Mock::given(method("POST"))
        .and(path("/api/v1/channels/30/messages"))
        .and(body_partial_json(
            json!({"cards":[{"title":"You're in!"}],"previews":false}),
        ))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount_as_scoped(&server)
        .await;
    let connected = async {
        let mut socket = ready_session(&listener).await;
        for (kind, server_id) in [
            ("MEMBER_JOIN", "11"),
            ("MEMBER_UPDATE", "10"),
            ("MEMBER_JOIN", "10"),
            ("MEMBER_JOIN", "10"),
        ] {
            let frame = json!({"t":kind,"d":{"server_id":server_id,"member":{"user":{"id":"35"}}}});
            socket.send(Message::text(frame.to_string())).await.unwrap();
        }
        post.wait_until_satisfied().await;
        exchange(
            &server,
            &mut socket,
            (
                announcement("4", "chat", "ping"),
                json!({"cards":[{"title":"Pong! Right on time."}]}),
            ),
        )
        .await;
        Ok(())
    };
    timeout(
        TIMEOUT,
        run_with_settings(&server, &listener, router, connected, Some(("10:20", &url))),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(server.received_requests().await.unwrap().len(), 5);
    remove_fixture(&file).await;
}

#[tokio::test]
async fn panel_publication_and_owner_actions_require_fresh_scope_and_one_confirmation() {
    let http = MockServer::start().await;
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let file = format!(
        "moderation-{}-{}.sqlite3",
        std::process::id(),
        listener.local_addr().unwrap().port()
    );
    assert!(!std::path::Path::new(&file).exists());
    let url = format!("sqlite://{file}?mode=rwc");
    Mock::given(method("DELETE"))
        .and(path("/api/v1/servers/10/members/42"))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&http)
        .await;
    Mock::given(method("PUT"))
        .and(path("/api/v1/servers/10/bans/42"))
        .respond_with(ResponseTemplate::new(403))
        .expect(1)
        .mount(&http)
        .await;
    let run = async {
        let mut socket = accept_async(listener.accept().await.unwrap().0)
            .await
            .unwrap();
        let ready = json!({"t":"READY","d":{"me":{"id":"77"},"servers":[
            {"id":"10","owner_id":"20","members":[{"user":{"id":"42","username":"Luca"}}],
             "channels":[{"id":"30","kind":"text","name":"support"},{"id":"31","kind":"text","name":"general"}]}]}});
        socket.send(Message::text(ready.to_string())).await.unwrap();
        for (id, name, title) in [
            ("1", "desk:edit:preview", "How can we help?"),
            ("2", "desk:edit:confirm:1", "Refresh required"),
            ("3", "desk:edit:confirm:1", "How can we help?"),
            ("4", "desk:edit:confirm:1", "Refresh required"),
            ("5", "kick", "Cannot verify access"),
            ("6", "kick", "Kick"),
            ("7", "enforce:apply:6", "Access unavailable"),
            ("8", "kick", "Kick"),
            ("9", "enforce:apply:8", "Refresh required"),
            ("10", "enforce:apply:8", "Confirmed by Matador"),
            ("11", "enforce:apply:8", "Refresh required"),
            ("12", "ban", "Ban"),
            ("13", "enforce:apply:12", "Unable to confirm"),
            ("14", "enforce:log:0", "Action log"),
        ] {
            let mut event = announcement(
                id,
                if name.contains(':') {
                    "button"
                } else {
                    "command"
                },
                name,
            );
            event["permissions"] = json!(if id == "7" { "0" } else { "1" });
            if id == "5" {
                event["person"] = json!({"id":"21"});
            }
            if matches!(id, "2" | "9") {
                event["channel"] = json!({"id":"31"});
            }
            if matches!(name, "kick" | "ban") {
                event["options"] = json!({"member":"42","reason":"local case"});
            }
            let mut expected = json!({"cards":[{"title":title}]});
            if id != "3" {
                expected["private"] = json!(true);
            }
            exchange(&http, &mut socket, (event, expected)).await;
        }
        Ok(())
    };
    timeout(
        Duration::from_secs(12),
        run_with_settings(&http, &listener, None, run, Some(("10:20,10:21", &url))),
    )
    .await
    .unwrap()
    .unwrap();
    let requests = http.received_requests().await.unwrap();
    let published = requests
        .iter()
        .find(|r| r.url.path() == "/api/v1/interactions/3/fixture")
        .unwrap()
        .body_json::<Value>()
        .unwrap();
    assert!(published.get("private").is_none() && published.get("update").is_none());
    assert_eq!(published["cards"].as_array().unwrap().len(), 2);
    assert_eq!(published["buttons"][1]["id"], "desk:open:10:0:1");
    assert!(!published.to_string().contains("Publish here"));
    assert_eq!(requests.len(), 16);
    remove_fixture(&file).await;
}

#[tokio::test]
async fn owner_channel_picker_rechecks_permission_offered_choices_and_channel_removal() {
    let server = MockServer::start().await;
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let file = format!(
        "owner-{}-{}.sqlite3",
        std::process::id(),
        listener.local_addr().unwrap().port()
    );
    assert!(!std::path::Path::new(&file).exists());
    let url = format!("sqlite://{file}?mode=rwc");
    let run = async {
        let (stream, _) = listener.accept().await.unwrap();
        let mut socket = accept_async(stream).await.unwrap();
        let ready = json!({"t":"READY","d":{"servers":[
            {"id":"10","owner_id":"20","channels":[{"id":"30","kind":"text","name":"staff"},
            {"id":"31","kind":"text","name":"welcome"},{"id":"32","kind":"voice","name":"stage"}]},
            {"id":"11","owner_id":"21","channels":[{"id":"99","kind":"text","name":"hidden"}]}
        ]}});
        socket.send(Message::text(ready.to_string())).await.unwrap();
        let denied = json!({"cards":[{"title":"Admin access needed"}],"private":true});
        let expired = json!({"cards":[{"title":"This panel is out of date"}]});
        let menu = json!({"menus":[{"choices":[{"label":"#staff","value":"30"},{"label":"#welcome","value":"31"}]}]});
        let home = json!({"cards":[{"title":"Server settings"}]});
        let preview = json!({"cards":[{"title":"You're in!"}]});
        exchange(
            &server,
            &mut socket,
            (announcement("1", "command", "config"), denied.clone()),
        )
        .await;
        let mut impostor = announcement("2", "command", "config");
        impostor["person"] = json!({"id":"22"});
        impostor["permissions"] = json!("1");
        exchange(&server, &mut socket, (impostor, denied.clone())).await;
        for (id, kind, action, expected) in [
            ("3", "command", "config", home.clone()),
            ("4", "button", "cfg:welcome:3", preview.clone()),
            ("5", "button", "cfg:channels:4", menu.clone()),
            ("6", "menu", "cfg:destination:5", expired),
            ("7", "command", "config", home),
            ("8", "button", "cfg:welcome:7", preview.clone()),
            ("9", "button", "cfg:channels:8", menu),
            ("10", "menu", "cfg:destination:9", preview),
            ("11", "button", "cfg:save:10", denied),
            (
                "12",
                "button",
                "cfg:save:10",
                json!({"cards":[{"title":"Channel unavailable"}]}),
            ),
        ] {
            let mut event = announcement(id, kind, action);
            event["permissions"] = json!(if id == "11" { "0" } else { "1" });
            if kind == "menu" {
                event["values"] = json!([if id == "6" { "99" } else { "31" }]);
            }
            if id == "12" {
                socket
                    .send(Message::text(
                        r#"{"t":"CHANNEL_DELETE","d":{"server_id":"10","id":"31"}}"#,
                    ))
                    .await
                    .unwrap();
            }
            exchange(&server, &mut socket, (event, expected)).await;
        }
        Ok(())
    };
    let router = commands::router(Default::default(), Default::default()).unwrap();
    timeout(
        TIMEOUT,
        run_with_settings(&server, &listener, router, run, Some(("owner", &url))),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(server.received_requests().await.unwrap().len(), 12);
    remove_fixture(&file).await;
}

#[tokio::test]
async fn clear_needs_no_setup_and_never_replaces_a_pinned_target_with_an_older_message() {
    let http = MockServer::start().await;
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let history = json!([{"id":"9","channel_id":"30"},{"id":"10","channel_id":"30"},{"id":"11","channel_id":"30"}]);
    Mock::given(method("GET"))
        .and(path("/api/v1/channels/30/messages"))
        .and(wiremock::matchers::query_param("after", "10"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!([{"id":"12","channel_id":"30"}])),
        )
        .up_to_n_times(1)
        .expect(1)
        .mount(&http)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v1/channels/30/messages"))
        .and(wiremock::matchers::query_param("after", "10"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!([{"id":"11","channel_id":"30"}])),
        )
        .expect(3)
        .mount(&http)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v1/channels/30/messages"))
        .respond_with(ResponseTemplate::new(200).set_body_json(history))
        .expect(4)
        .mount(&http)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v1/channels/30/pins"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!([{"id":"11","channel_id":"30"}])),
        )
        .expect(5)
        .mount(&http)
        .await;
    Mock::given(method("DELETE"))
        .and(path("/api/v1/channels/30/messages/10"))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&http)
        .await;
    let run = async {
        let mut socket = accept_async(listener.accept().await.unwrap().0)
            .await
            .unwrap();
        socket
            .send(Message::text(
                json!({"t":"READY","d":{"servers":[{"id":"10","channels":[
            {"id":"30","kind":"text","name":"lobby"},{"id":"31","kind":"text","name":"other"}]}]}})
                .to_string(),
            ))
            .await
            .unwrap();
        let denied = json!({"cards":[{"title":"No messages deleted"}]});
        let preview = json!({"cards":[{"title":"Messages to delete: 1"}]});
        for (id, name, expected) in [
            ("1", "clear", denied.clone()),
            ("2", "clear", denied.clone()),
            ("5", "clear", denied.clone()),
            ("6", "clear", preview.clone()),
            ("7", "cleanup:delete:6", denied.clone()),
            ("8", "cleanup:delete:6", denied.clone()),
            ("9", "cleanup:delete:6", denied.clone()),
            ("10", "cleanup:cancel:6", denied.clone()),
            ("11", "cleanup:delete:6", denied.clone()),
            ("16", "clear", preview.clone()),
            ("17", "clear", preview),
            ("18", "cleanup:delete:16", denied.clone()),
            (
                "19",
                "cleanup:delete:17",
                json!({"cards":[{"title":"Confirmed: 1/1"}]}),
            ),
            ("20", "cleanup:delete:17", denied),
        ] {
            let mut event = announcement(
                id,
                if name.contains(':') {
                    "button"
                } else {
                    "command"
                },
                name,
            );
            if !matches!(id, "1" | "7") {
                event["permissions"] = json!("73728");
            }
            if id == "8" {
                event["person"]["id"] = json!("21");
            }
            if id == "9" {
                event["channel"]["id"] = json!("31");
            }
            if name == "clear" {
                event["options"] = json!({"count":if id=="5"{2.5}else{2.0}});
            }
            exchange(&http, &mut socket, (event, expected)).await;
        }
        Ok(())
    };
    timeout(
        Duration::from_secs(12),
        run_with_settings(&http, &listener, None, run, None),
    )
    .await
    .unwrap()
    .unwrap();
    let requests = http.received_requests().await.unwrap();
    assert_eq!(
        requests
            .iter()
            .filter(|r| r.method.as_str() == "DELETE")
            .count(),
        1
    );
}

#[tokio::test]
async fn replies_follow_server_emoji_changes_and_never_use_raw_codes_in_controls() {
    let server = MockServer::start().await;
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let file = format!(
        "ui-{}-{}.sqlite3",
        std::process::id(),
        listener.local_addr().unwrap().port()
    );
    assert!(!std::path::Path::new(&file).exists());
    let url = format!("sqlite://{file}?mode=rwc");
    let run = async {
        let (stream, _) = listener.accept().await.unwrap();
        let mut socket = accept_async(stream).await.unwrap();
        let ready = json!({"t":"READY","d":{"servers":[
            {"id":"10","emoji":[{"name":"q_happy"},{"name":"q_ping"},{"name":"Q_INFO"}]},
            {"id":"11","emoji":[{"name":"q_wink"}]}
        ]}});
        socket.send(Message::text(ready.to_string())).await.unwrap();
        for (id, server_id) in [("1", "10"), ("2", "11"), ("3", "10"), ("4", "11")] {
            if id == "3" {
                socket
                    .send(Message::text(
                        r#"{"t":"SERVER_UPDATE","d":{"id":"10","emoji":[]}}"#,
                    ))
                    .await
                    .unwrap();
            }
            let mut event = announcement(id, "command", "help");
            event["server_id"] = json!(server_id);
            if id == "4" {
                event["permissions"] = json!(
                    (Mask::MANAGE_MESSAGES | Mask::READ_HISTORY)
                        .bits()
                        .to_string()
                );
            }
            exchange(&server, &mut socket, (event, json!({"private":true}))).await;
        }
        Ok(())
    };
    timeout(
        TIMEOUT,
        run_with_settings(&server, &listener, None, run, Some(("10:20", &url))),
    )
    .await
    .unwrap()
    .unwrap();
    let requests = server.received_requests().await.unwrap();
    let replies: Vec<Value> = requests.iter().map(|r| r.body_json().unwrap()).collect();
    let help = &replies[0];
    assert_eq!(help["cards"].as_array().unwrap().len(), 4);
    assert!(help["cards"][2].to_string().contains("/ticket"));
    assert!(help["cards"][3].to_string().contains("/clear"));
    assert!(!replies[1].to_string().contains("/ticket"));
    assert!(!replies[1].to_string().contains("/clear"));
    assert!(replies[3].to_string().contains("/clear"));
    assert!(!replies[3].to_string().contains("/setup"));
    assert!(
        help["cards"][0]["text"]
            .as_str()
            .unwrap()
            .starts_with(":q_happy: ")
    );
    assert!(
        help["cards"][0]["fields"][0]["value"]
            .as_str()
            .unwrap()
            .starts_with(":q_ping: ")
    );
    assert!(!help.to_string().contains(":q_info:"));
    assert!(!help["buttons"].to_string().contains(":q_"));
    for card in help["cards"].as_array().unwrap() {
        for field in ["title", "footer"] {
            assert!(!card[field].to_string().contains(":q_"));
        }
        for field in card["fields"].as_array().unwrap() {
            assert!(!field["name"].to_string().contains(":q_"));
        }
    }
    assert_eq!(replies[1]["cards"].as_array().unwrap().len(), 2);
    assert!(replies[1]["cards"][1].to_string().contains("/id"));
    for name in ["/flip", "/rps", "/teams"] {
        assert!(replies[1]["cards"][1].to_string().contains(name));
    }
    assert!(!replies[1].to_string().contains("/server"));
    assert!(replies[1..].iter().all(|r| !r.to_string().contains(":q_")));
    remove_fixture(&file).await;
}

#[tokio::test]
async fn setup_installs_only_missing_icons_after_consent_and_never_replays_uncertain_posts() {
    let server = MockServer::start().await;
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let file = format!(
        "setup-{}-{}.sqlite3",
        std::process::id(),
        listener.local_addr().unwrap().port()
    );
    assert!(!std::path::Path::new(&file).exists());
    let url = format!("sqlite://{file}?mode=rwc");
    Mock::given(method("POST"))
        .and(path("/api/v1/media"))
        .and(wiremock::matchers::header("content-type", "image/png"))
        .respond_with(ResponseTemplate::new(201).set_body_json("u-pack"))
        .expect(2)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/v1/servers/10/emoji"))
        .and(body_partial_json(json!({"name":"q_wink"})))
        .respond_with(ResponseTemplate::new(403))
        .up_to_n_times(1)
        .with_priority(1)
        .expect(1)
        .mount(&server)
        .await;
    for (name, status) in [("q_wink", 204), ("q_check", 503)] {
        Mock::given(method("POST"))
            .and(path("/api/v1/servers/10/emoji"))
            .and(wiremock::matchers::body_json(
                json!({"name":name,"picture":"u-pack"}),
            ))
            .respond_with(ResponseTemplate::new(status))
            .expect(1)
            .mount(&server)
            .await;
    }
    for extra_requests in [2, 3, 0] {
        let run = async {
            let (stream, _) = listener.accept().await.unwrap();
            let mut socket = accept_async(stream).await.unwrap();
            let ready = json!({"t":"READY","d":{"servers":[{"id":"10",
                "emoji":[{"name":"Q_HAPPY"},{"name":"q_home"}]}]}});
            socket.send(Message::text(ready.to_string())).await.unwrap();
            let before = server.received_requests().await.unwrap().len();
            for (id, kind, name) in [("1", "command", "setup"), ("2", "button", "cfg:icons:1")] {
                exchange(
                    &server,
                    &mut socket,
                    (announcement(id, kind, name), json!({"private":true})),
                )
                .await;
            }
            let mut wrong = announcement("3", "button", "cfg:install:2");
            wrong["person"] = json!({"id":"22"});
            exchange(
                &server,
                &mut socket,
                (wrong, json!({"cards":[{"title":"Admin access needed"}]})),
            )
            .await;
            assert_eq!(server.received_requests().await.unwrap().len(), before + 3);
            let install = announcement("4", "button", "cfg:install:2");
            exchange(
                &server,
                &mut socket,
                (
                    install,
                    json!({"private":true,"cards":[{"title":"Icon setup paused"}]}),
                ),
            )
            .await;
            exchange(
                &server,
                &mut socket,
                (
                    announcement("5", "button", "cfg:install:2"),
                    json!({"cards":[{"title":"This panel is out of date"}]}),
                ),
            )
            .await;
            assert_eq!(
                server.received_requests().await.unwrap().len(),
                before + 5 + extra_requests
            );
            Ok(())
        };
        let router = commands::router(Default::default(), Default::default()).unwrap();
        timeout(
            TIMEOUT,
            run_with_settings(&server, &listener, router, run, Some(("10:20", &url))),
        )
        .await
        .unwrap()
        .unwrap();
    }
    remove_fixture(&file).await;
}

fn local_gateway(listener: &TcpListener) -> Gateway {
    let url = Url::parse(&format!("http://{}", listener.local_addr().unwrap())).unwrap();
    Gateway::with_origin(url, BotToken::parse("fixture").unwrap()).unwrap()
}

async fn send_gateway_events(listener: &TcpListener) {
    let (stream, _) = listener.accept().await.unwrap();
    let mut socket = accept_async(stream).await.unwrap();
    for event in [
        r#"{"t":"INTERACTION","d":{"id":"1","token":"fixture","kind":"command","name":"ping"}}"#,
        r#"{"t":"READY","d":{"servers":[{"id":"30"}]}}"#,
        r#"{"t":"INTERACTION","d":{"id":"bad"}}"#,
        r#"{"t":"INTERACTION","d":{"id":"3","token":"fixture","kind":"person","name":"ping"}}"#,
        r#"{"t":"INTERACTION","d":{"id":"4","token":"fixture","kind":"chat","name":"unknown"}}"#,
        r#"{"t":"INTERACTION","d":{"id":"2","token":"fixture","kind":"command","name":"ping"}}"#,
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
    let gateway = Gateway::with_origin(url, BotToken::parse("fixture").unwrap()).unwrap();
    let error = timeout(TIMEOUT, gateway.listen(|_| async {}))
        .await
        .unwrap()
        .unwrap_err();
    assert!(matches!(error, Error::GatewayHandshake { status: 403 }));
    assert!(!format!("{error} {error:?}").contains("private-marker"));
}

#[tokio::test]
async fn registration_failure_stops_before_the_gateway_without_logging_server_text() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/v1/bot"))
        .respond_with(ResponseTemplate::new(403).set_body_json(json!({
            "code":"private-marker", "message":"sensitive-marker"
        })))
        .expect(1)
        .mount(&server)
        .await;
    let router = commands::router(Default::default(), Default::default()).unwrap();
    let result = run_until(
        local_config(&server.uri()),
        router,
        Startup::RegisterOnly,
        std::future::pending(),
    );
    let error = timeout(TIMEOUT, result).await.unwrap().unwrap_err();
    assert!(error.to_string().contains("403"));
    assert!(!format!("{error:?} {error}").contains("marker"));
    assert_eq!(server.received_requests().await.unwrap().len(), 1);
}

#[tokio::test]
async fn cancellation_before_startup_prevents_command_replacement() {
    let server = MockServer::start().await;
    let router = commands::router(Default::default(), Default::default()).unwrap();
    let error = run_until(
        local_config(&server.uri()),
        router,
        Startup::RegisterOnly,
        async { Ok(()) },
    )
    .await
    .unwrap_err();
    assert!(matches!(error, QuesadillaError::RegistrationInterrupted));
    assert!(server.received_requests().await.unwrap().is_empty());
}
