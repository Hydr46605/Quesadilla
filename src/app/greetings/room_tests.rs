use std::time::Duration;

use futures_util::SinkExt;
use tokio::net::TcpListener;
use tokio::time::timeout;
use tokio_tungstenite::{accept_async, tungstenite::Message as WsMessage};
use torero::events::CacheStatus;
use torero::{BotToken, Gateway, ServerCache};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::*;
use crate::app::tickets;

fn ready(bot_permissions: &str) -> String {
    format!(
        r#"{{"t":"READY","d":{{"me":{{"id":"77"}},"servers":[{{"id":"10","name":"Fixture",
"channels":[
{{"id":"50","server_id":"10","name":"Tickets","kind":"category"}},
{{"id":"30","server_id":"10","name":"general","kind":"text"}}],
"roles":[
{{"id":"10","server_id":"10","name":"everyone","permissions":"1024"}},
{{"id":"60","server_id":"10","name":"Support","permissions":"0"}},
{{"id":"62","server_id":"10","name":"Bot","permissions":"{bot_permissions}"}}],
"members":[
{{"user":{{"id":"77","bot":true}},"server_id":"10","roles":["62"]}}
]}}]}}}}"#
    )
}

/// Feed the shared server directory over a loopback gateway and keep the
/// socket open so the snapshot stays available for the whole test.
async fn feed_with(directory: ServerCache, ready: &str) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let gateway = Gateway::with_origin(url.parse().unwrap(), BotToken::parse("fixture").unwrap())
        .unwrap()
        .with_server_cache(directory.clone())
        .with_server_snapshots();
    tokio::spawn(async move {
        let _ = gateway.listen(|_| async {}).await;
    });
    let ready = ready.to_owned();
    tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let mut socket = accept_async(stream).await.unwrap();
        socket.send(WsMessage::text(ready)).await.unwrap();
        loop {
            tokio::time::sleep(Duration::from_secs(30)).await;
        }
    });
    timeout(Duration::from_secs(5), async {
        while directory.status() != CacheStatus::Ready {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
}

fn room_router(store: &Store, api: &MockServer) -> Router {
    let app = config(Some(&api.uri()));
    let mut router = Router::new();
    tickets::register(
        &mut router,
        Arc::new(config(None).servers.unwrap()),
        store.pool(),
        Client::with_origin(app.base_url, app.token).unwrap(),
    )
    .unwrap();
    router
}

/// A room router whose directory is fed with the synthetic server snapshot.
/// Like feed_with, but the returned sender pushes later gateway events
/// (SERVER_UPDATE) into the same socket, so snapshot changes are real cache
/// updates rather than re-fed fixtures.
async fn feed_with_control(
    directory: ServerCache,
    ready: &str,
) -> tokio::sync::mpsc::Sender<String> {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let gateway = Gateway::with_origin(url.parse().unwrap(), BotToken::parse("fixture").unwrap())
        .unwrap()
        .with_server_cache(directory.clone())
        .with_server_snapshots();
    tokio::spawn(async move {
        let _ = gateway.listen(|_| async {}).await;
    });
    let ready = ready.to_owned();
    let (tx, mut rx) = tokio::sync::mpsc::channel::<String>(8);
    tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let mut socket = accept_async(stream).await.unwrap();
        socket.send(WsMessage::text(ready)).await.unwrap();
        while let Some(update) = rx.recv().await {
            if socket.send(WsMessage::text(update)).await.is_err() {
                break;
            }
        }
    });
    timeout(Duration::from_secs(5), async {
        while directory.status() != CacheStatus::Ready {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    tx
}

async fn fed_router(store: &Store, api: &MockServer) -> Router {
    fed_router_perms(store, api, "12").await
}

async fn fed_router_perms(store: &Store, api: &MockServer, bot_permissions: &str) -> Router {
    let app = config(Some(&api.uri()));
    let settings = Arc::new(config(None).servers.unwrap());
    feed_with(settings.admins.directory.clone(), &ready(bot_permissions)).await;
    let mut router = Router::new();
    tickets::register(
        &mut router,
        settings,
        store.pool(),
        Client::with_origin(app.base_url, app.token).unwrap(),
    )
    .unwrap();
    router
}

fn event(id: u32, name: &str, person: &str) -> Value {
    let mut e = interaction(id, name);
    e["person_id"] = json!(person);
    e["kind"] = json!(if name.starts_with("desk:submit:") {
        "form"
    } else if name.contains(':') {
        "button"
    } else {
        "command"
    });
    e
}

fn menu(id: u32, name: &str, person: &str, value: &str) -> Value {
    let mut e = event(id, name, person);
    e["kind"] = json!("menu");
    e["values"] = json!([value]);
    e
}

fn inside(mut e: Value, channel: &str) -> Value {
    e["channel_id"] = json!(channel);
    e
}

fn create_receipt() -> Value {
    json!({"id":"900","server_id":"10","parent_id":"50","kind":"text","overwrites":[
        {"target":"10","member":false,"allow":"0","deny":"1024"},
        {"target":"42","member":true,"allow":"68608","deny":"0"},
        {"target":"60","member":false,"allow":"68608","deny":"0"},
        {"target":"77","member":true,"allow":"68608","deny":"0"}
    ]})
}

fn member_roles(person: &str, roles: &[&str]) -> Value {
    json!({"user":{"id":person},"server_id":"10","roles":roles})
}

/// Drive the whole admin setup: category, staff role, default prefix, confirm.
/// Every step embeds the nonce of the interaction that offered it.
async fn configure(router: &Router) {
    configure_role(router, 1, "60", "Support").await;
}

async fn configure_role(router: &Router, base: u32, role: &str, label: &str) {
    let home = route(router, event(base, "desk:room:setup", "20")).await;
    assert!(home.to_string().contains("Private channels"), "{home}");
    let categories = route(router, event(base + 1, "desk:room:begin", "20")).await;
    let menu_id = categories["menus"][0]["id"].as_str().unwrap().to_owned();
    assert_eq!(
        menu_id,
        format!("desk:room:cat:{}:0", base + 1),
        "{categories}"
    );
    let labels = categories["menus"][0]["choices"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["label"].as_str().unwrap().to_owned())
        .collect::<Vec<_>>();
    assert_eq!(labels, ["Tickets"], "{categories}");
    let roles = route(router, menu(base + 2, &menu_id, "20", "50")).await;
    let role_menu = roles["menus"][0]["id"].as_str().unwrap().to_owned();
    assert_eq!(
        role_menu,
        format!("desk:room:role:{}:0", base + 2),
        "{roles}"
    );
    let role_labels = roles["menus"][0]["choices"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["label"].as_str().unwrap().to_owned())
        .collect::<Vec<_>>();
    assert!(role_labels.contains(&"Support".to_owned()), "{roles}");
    assert!(!role_labels.iter().any(|l| l == "everyone"), "{roles}");
    let summary = route(router, menu(base + 3, &role_menu, "20", role)).await;
    assert!(summary.to_string().contains(label), "{summary}");
    let confirmed = route(
        router,
        event(base + 4, &format!("desk:confirm:{}", base + 3), "20"),
    )
    .await;
    assert!(
        confirmed.to_string().contains("Ticket channels active"),
        "{confirmed}"
    );
}

async fn open_ticket(router: &Router, open_id: u32) -> Value {
    // The published panel path: server 10, panel version 1 after setup, slot 0.
    let panel = route(router, event(open_id, "desk:open:10:1:0", "42")).await;
    assert!(panel.get("form").is_some(), "{panel}");
    let mut submit = event(open_id + 1, &format!("desk:submit:{open_id}"), "42");
    submit["options"] = json!({"subject":"Private problem","body":"private-marker @all"});
    route(router, submit).await
}

async fn mount_creation(api: &MockServer) {
    Mock::given(method("POST"))
        .and(path("/api/v1/servers/10/channels"))
        .respond_with(ResponseTemplate::new(201).set_body_json(create_receipt()))
        .up_to_n_times(1)
        .expect(1)
        .mount(api)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/v1/channels/900/messages"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({"id":"901","channel_id":"900"})),
        )
        .up_to_n_times(1)
        .expect(1)
        .mount(api)
        .await;
    Mock::given(method("PATCH"))
        .and(path("/api/v1/channels/900/messages/901"))
        .respond_with(ResponseTemplate::new(204))
        .mount(api)
        .await;
}

async fn room_row(store: &Store, id: &str) -> (String, Option<String>, Option<String>, i64) {
    sqlx::query_as::<_, (String, Option<String>, Option<String>, i64)>(
        "SELECT state,assigned,reason,revision FROM ticket_channels WHERE ticket_id=$1",
    )
    .bind(id)
    .fetch_one(&store.pool())
    .await
    .unwrap()
}

#[tokio::test]
async fn channel_tickets_run_from_setup_to_archive_with_recovery() {
    channel_lifecycle(Store::open("sqlite::memory:").await.unwrap()).await;
}

#[tokio::test]
#[ignore = "requires a dedicated temporary PostgreSQL test database"]
async fn postgres_channel_tickets_run_full_lifecycle() {
    let url = std::env::var("QUESADILLA_TEST_POSTGRES").expect("set a test database");
    assert!(url.starts_with("postgres://") || url.starts_with("postgresql://"));
    channel_lifecycle(Store::open(&url).await.unwrap()).await;
}

async fn channel_lifecycle(store: Store) {
    let api = MockServer::start().await;
    mount_creation(&api).await;
    Mock::given(method("PUT"))
        .and(path("/api/v1/channels/900/overwrites/42"))
        .respond_with(ResponseTemplate::new(204))
        .expect(4)
        .mount(&api)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v1/servers/10/members/25"))
        .respond_with(ResponseTemplate::new(200).set_body_json(member_roles("25", &["60"])))
        .mount(&api)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v1/servers/10/members/42"))
        .respond_with(ResponseTemplate::new(200).set_body_json(member_roles("42", &[])))
        .mount(&api)
        .await;

    let router = fed_router(&store, &api).await;
    configure(&router).await;

    // The public submit creates exactly one channel and answers privately.
    // The ticket id is the nonce of the intake form interaction: "6".
    let opened = open_ticket(&router, 6).await;
    assert!(opened.to_string().contains("<#900>"), "{opened}");
    assert!(opened["private"] == true);

    // The panel posted in the channel is sanitized and complete, and the
    // creation body matches the four required rules exactly.
    tokio::time::timeout(Duration::from_secs(2), async {
        while api.received_requests().await.unwrap().len() < 2 {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    let mut create_body = None;
    let mut panel_body = String::new();
    for request in api.received_requests().await.unwrap() {
        if request.url.path() == "/api/v1/servers/10/channels" {
            create_body = Some(serde_json::from_slice::<Value>(&request.body).unwrap());
        } else if request.url.path() == "/api/v1/channels/900/messages" {
            panel_body = String::from_utf8(request.body).unwrap();
        }
    }
    let create_body = create_body.expect("exactly one creation");
    let expected_rules = json!([
        {"target":"10","member":false,"allow":"0","deny":"1024"},
        {"target":"42","member":true,"allow":"68608","deny":"0"},
        {"target":"60","member":false,"allow":"68608","deny":"0"},
        {"target":"77","member":true,"allow":"68608","deny":"0"}
    ]);
    assert_eq!(create_body["name"], json!("ticket-0001"), "{create_body}");
    assert_eq!(create_body["parent_id"], json!("50"), "{create_body}");
    assert_eq!(create_body["kind"], json!("text"), "{create_body}");
    assert_eq!(create_body["overwrites"], expected_rules, "{create_body}");
    assert!(!panel_body.contains("@all"), "{panel_body}");
    assert!(panel_body.contains("private-marker"), "{panel_body}");
    assert!(panel_body.contains("desk:room:claim:6:1"), "{panel_body}");
    assert!(panel_body.contains("desk:room:close:6:1"), "{panel_body}");

    // A duplicate intake is redirected to the existing channel, never duplicated.
    let duplicate = route(&router, event(8, "desk:new", "42")).await;
    assert!(duplicate.to_string().contains("<#900>"), "{duplicate}");

    // A forged click from the wrong channel or revision is refused.
    let forged = route(
        &router,
        inside(event(15, "desk:room:claim:6:1", "25"), "30"),
    )
    .await;
    assert!(
        forged.to_string().contains("Access unavailable"),
        "{forged}"
    );
    let stale_rev = route(
        &router,
        inside(event(16, "desk:room:claim:6:9", "25"), "900"),
    )
    .await;
    assert!(
        stale_rev.to_string().contains("Access unavailable"),
        "{stale_rev}"
    );

    // The requester cannot claim even inside the channel.
    let self_claim = route(
        &router,
        inside(event(17, "desk:room:claim:6:1", "42"), "900"),
    )
    .await;
    assert!(
        self_claim.to_string().contains("Access unavailable"),
        "{self_claim}"
    );

    // A staff role holder claims inside the bound channel; revision becomes 2.
    let claimed = route(
        &router,
        inside(event(18, "desk:room:claim:6:1", "25"), "900"),
    )
    .await;
    assert!(claimed.to_string().contains("claimed"), "{claimed}");

    // Close with reason: form, confirmation, then the read-only overwrite.
    let form = route(
        &router,
        inside(event(19, "desk:room:close:6:2", "42"), "900"),
    )
    .await;
    assert!(form.get("form").is_some(), "{form}");
    let mut reason = event(20, "desk:submit:19", "42");
    reason["channel_id"] = json!("900");
    reason["options"] = json!({"reason":"Solved elsewhere"});
    let confirm = route(&router, reason).await;
    assert!(
        confirm.to_string().contains("Solved elsewhere"),
        "{confirm}"
    );
    let closed = route(&router, inside(event(21, "desk:confirm:20", "42"), "900")).await;
    assert!(closed.to_string().contains("closed"), "{closed}");
    let (state, _, close_reason, _) = room_row(&store, "6").await;
    assert_eq!(state, "closed");
    assert_eq!(close_reason.as_deref(), Some("Solved elsewhere"));
    let mut readonly = false;
    for request in api.received_requests().await.unwrap() {
        if request.url.path() == "/api/v1/channels/900/overwrites/42" {
            let body = String::from_utf8(request.body).unwrap();
            if body.contains("\"deny\":\"2048\"") {
                readonly = true;
            }
        }
    }
    assert!(
        readonly,
        "requester overwrite must deny sending when closed"
    );

    // The requester can never reopen a closed channel; staff can, and the
    // successful reopen clears the assignment, the reason and restores write
    // access.
    let denied = route(
        &router,
        inside(event(22, "desk:room:reopen:6:4", "42"), "900"),
    )
    .await;
    assert!(!denied.to_string().contains("reopened"), "{denied}");
    let reopened = route(
        &router,
        inside(event(22, "desk:room:reopen:6:4", "25"), "900"),
    )
    .await;
    assert!(reopened.to_string().contains("reopened"), "{reopened}");
    let (state, assigned, reason, _) = room_row(&store, "6").await;
    assert_eq!(state, "open");
    assert_eq!(assigned, None, "reopen must clear the assignment");
    assert_eq!(reason, None, "reopen must clear the close reason");

    // A restarted router recovers the controls inside the channel.
    let restarted = fed_router(&store, &api).await;
    let recovery = route(&restarted, inside(event(23, "ticket", "42"), "900")).await;
    assert!(
        recovery.to_string().contains("desk:room:close:6:6"),
        "{recovery}"
    );
    // An outsider in the channel sees neither subject nor controls.
    let outsider = route(&restarted, inside(event(40, "ticket", "99"), "900")).await;
    assert!(
        !outsider.to_string().contains("Private problem")
            && !outsider.to_string().contains("desk:room:"),
        "{outsider}"
    );

    // Close again, then archive as staff after confirmation.
    route(
        &restarted,
        inside(event(24, "desk:room:close:6:6", "25"), "900"),
    )
    .await;
    let mut reason = event(25, "desk:submit:24", "25");
    reason["channel_id"] = json!("900");
    reason["options"] = json!({"reason":"Resolved"});
    route(&restarted, reason).await;
    route(
        &restarted,
        inside(event(26, "desk:confirm:25", "25"), "900"),
    )
    .await;
    let ask = route(
        &restarted,
        inside(event(27, "desk:room:archive:6:8", "25"), "900"),
    )
    .await;
    assert!(ask.to_string().contains("Archive ticket?"), "{ask}");
    let archived = route(
        &restarted,
        inside(event(28, "desk:confirm:27", "25"), "900"),
    )
    .await;
    assert!(archived.to_string().contains("archived"), "{archived}");
    let (state, _, kept_reason, _) = room_row(&store, "6").await;
    assert_eq!(state, "archived");
    assert_eq!(
        kept_reason.as_deref(),
        Some("Resolved"),
        "archive preserves the close reason"
    );
    let mut hidden = false;
    for request in api.received_requests().await.unwrap() {
        if request.url.path() == "/api/v1/channels/900/overwrites/42" {
            let body = String::from_utf8(request.body).unwrap();
            if body.contains("\"deny\":\"3072\"") {
                hidden = true;
            }
        }
    }
    assert!(hidden, "archive must deny viewing and sending");

    // The legacy desk view for staff offers the channel queue.
    let home = route(&restarted, event(29, "ticket", "20")).await;
    assert!(
        home.to_string().contains("desk:room:queue:open:0"),
        "{home}"
    );
}

#[tokio::test]
async fn close_overwrite_failure_retries_once_with_reason_preserved() {
    let api = MockServer::start().await;
    mount_creation(&api).await;
    Mock::given(method("GET"))
        .and(path("/api/v1/servers/10/members/25"))
        .respond_with(ResponseTemplate::new(200).set_body_json(member_roles("25", &["60"])))
        .mount(&api)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v1/servers/10/members/42"))
        .respond_with(ResponseTemplate::new(200).set_body_json(member_roles("42", &[])))
        .mount(&api)
        .await;
    let store = Store::open("sqlite::memory:").await.unwrap();
    let router = fed_router(&store, &api).await;
    configure(&router).await;
    open_ticket(&router, 6).await;

    // Close with a reason while the overwrite endpoint is unmounted: the write
    // fails and the ticket must stay open with the reason held in pending.
    route(
        &router,
        inside(event(8, "desk:room:close:6:1", "42"), "900"),
    )
    .await;
    let mut reason = event(9, "desk:submit:8", "42");
    reason["channel_id"] = json!("900");
    reason["options"] = json!({"reason":"Need follow-up"});
    route(&router, reason).await;
    let failed = route(&router, inside(event(10, "desk:confirm:9", "42"), "900")).await;
    assert!(failed.to_string().contains("not confirmed"), "{failed}");
    assert!(
        failed.to_string().contains("desk:room:retry:6:2"),
        "{failed}"
    );
    let (state, _, _, _) = room_row(&store, "6").await;
    assert_eq!(state, "open", "a failed close never reports success");
    let pending: Option<String> =
        sqlx::query_scalar("SELECT pending FROM ticket_channels WHERE ticket_id='6'")
            .fetch_one(&store.pool())
            .await
            .unwrap();
    assert_eq!(pending.as_deref(), Some("close"));

    // The requester cannot retry a staff control even as the owner.
    let own = route(
        &router,
        inside(event(11, "desk:room:retry:6:2", "42"), "900"),
    )
    .await;
    assert!(own.to_string().contains("Access unavailable"), "{own}");

    // A retry inside the grace window is refused before any write.
    let writes_before = api
        .received_requests()
        .await
        .unwrap()
        .iter()
        .filter(|r| r.url.path() == "/api/v1/channels/900/overwrites/42")
        .count();
    let early = route(
        &router,
        inside(event(12, "desk:room:retry:6:2", "25"), "900"),
    )
    .await;
    assert!(early.to_string().contains("settling"), "{early}");
    let writes_after = api
        .received_requests()
        .await
        .unwrap()
        .iter()
        .filter(|r| r.url.path() == "/api/v1/channels/900/overwrites/42")
        .count();
    assert_eq!(writes_before, writes_after, "an early retry must not write");

    // After the grace, staff retry completes the close with the same reason.
    sqlx::query("UPDATE ticket_channels SET updated_at=updated_at-100 WHERE ticket_id='6'")
        .execute(&store.pool())
        .await
        .unwrap();
    Mock::given(method("PUT"))
        .and(path("/api/v1/channels/900/overwrites/42"))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&api)
        .await;
    let retried = route(
        &router,
        inside(event(13, "desk:room:retry:6:2", "25"), "900"),
    )
    .await;
    assert!(retried.to_string().contains("closed"), "{retried}");
    let (state, _, reason, _) = room_row(&store, "6").await;
    assert_eq!(state, "closed");
    assert_eq!(
        reason.as_deref(),
        Some("Need follow-up"),
        "the close reason survives the interrupted write"
    );
}

#[tokio::test]
async fn administrator_only_bot_configures_channels() {
    let api = MockServer::start().await;
    let store = Store::open("sqlite::memory:").await.unwrap();
    // Permission bit 1 is Administrator: no explicit manage flags anywhere.
    let router = fed_router_perms(&store, &api, "1").await;
    configure(&router).await;
}

#[tokio::test]
async fn stale_setup_nonces_cannot_pick_or_confirm() {
    let api = MockServer::start().await;
    let store = Store::open("sqlite::memory:").await.unwrap();
    let router = fed_router(&store, &api).await;
    route(&router, event(1, "desk:room:setup", "20")).await;
    route(&router, event(2, "desk:room:begin", "20")).await;
    // A forged nonce never picks.
    let forged = route(&router, menu(3, "desk:room:cat:99:0", "20", "50")).await;
    assert!(forged.to_string().contains("Refresh required"), "{forged}");
    // The real pick rebinds the nonce: replaying the same menu click dies.
    let roles = route(&router, menu(4, "desk:room:cat:2:0", "20", "50")).await;
    assert!(roles.to_string().contains("desk:room:role:4:0"), "{roles}");
    let replay = route(&router, menu(5, "desk:room:cat:2:0", "20", "50")).await;
    assert!(replay.to_string().contains("Refresh required"), "{replay}");
    // Confirming without completing the steps is impossible.
    let premature = route(&router, event(6, "desk:confirm:4", "20")).await;
    assert!(
        !premature.to_string().contains("Ticket channels active"),
        "{premature}"
    );
}

#[tokio::test]
async fn queue_pages_are_scoped_to_the_frozen_staff_role() {
    let api = MockServer::start().await;
    mount_creation(&api).await;
    Mock::given(method("GET"))
        .and(path("/api/v1/servers/10/members/25"))
        .respond_with(ResponseTemplate::new(200).set_body_json(member_roles("25", &["60"])))
        .mount(&api)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v1/servers/10/members/26"))
        .respond_with(ResponseTemplate::new(200).set_body_json(member_roles("26", &["62"])))
        .mount(&api)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v1/servers/10/members/42"))
        .respond_with(ResponseTemplate::new(200).set_body_json(member_roles("42", &[])))
        .mount(&api)
        .await;
    let store = Store::open("sqlite::memory:").await.unwrap();
    let router = fed_router(&store, &api).await;
    configure(&router).await;
    open_ticket(&router, 6).await;

    // A member of the configured staff role sees the row.
    let staff_view = route(&router, event(8, "desk:room:queue:open:0", "25")).await;
    assert!(
        staff_view.to_string().contains("Private problem"),
        "{staff_view}"
    );
    // A member of another role is refused even when the ticket exists.
    let outsider = route(&router, event(9, "desk:room:queue:open:0", "26")).await;
    assert!(
        outsider.to_string().contains("Access unavailable"),
        "{outsider}"
    );

    // Reconfigure the staff role to 62. The frozen row stays visible to the
    // original role and invisible to the new one.
    configure_role(&router, 10, "62", "Bot").await;
    let original = route(&router, event(15, "desk:room:queue:open:0", "25")).await;
    assert!(
        original.to_string().contains("Private problem"),
        "{original}"
    );
    let changed = route(&router, event(16, "desk:room:queue:open:0", "26")).await;
    assert!(
        !changed.to_string().contains("Private problem"),
        "a newer staff role must not read older tickets: {changed}"
    );
}

#[tokio::test]
async fn ticket_create_uncertain_is_never_replayed_or_abandoned_early() {
    let api = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/v1/servers/10/channels"))
        .respond_with(ResponseTemplate::new(500))
        .expect(1)
        .mount(&api)
        .await;
    let store = Store::open("sqlite::memory:").await.unwrap();
    let router = fed_router(&store, &api).await;
    configure(&router).await;
    let opened = open_ticket(&router, 6).await;
    assert!(
        opened.to_string().contains("Opening your channel")
            || opened.to_string().contains("Unable to confirm"),
        "{opened}"
    );
    // The reservation blocks a second attempt; nothing is retried blindly.
    let retry = route(&router, event(8, "desk:open:10:1:0", "42")).await;
    assert!(!retry.to_string().contains("<#900>"), "{retry}");
    assert!(retry.get("form").is_none(), "{retry}");
    tokio::time::sleep(Duration::from_millis(300)).await;
    let creates = api
        .received_requests()
        .await
        .unwrap()
        .iter()
        .filter(|r| r.url.path() == "/api/v1/servers/10/channels")
        .count();
    assert_eq!(creates, 1, "an uncertain create must never replay");
    // A fresh reservation cannot be abandoned before the grace period.
    let abandoned = route(&router, event(15, "desk:room:abandon:6:1", "20")).await;
    assert!(
        abandoned.to_string().contains("Refresh required")
            || abandoned.to_string().contains("Access unavailable"),
        "{abandoned}"
    );
}

#[tokio::test]
async fn legacy_tickets_stay_when_channels_are_not_configured() {
    let store = Store::open("sqlite::memory:").await.unwrap();
    let api = MockServer::start().await;
    let router = room_router(&store, &api);
    let home = route(&router, event(1, "desk:room:setup", "20")).await;
    assert!(home.to_string().contains("Not configured"), "{home}");
    let begin = route(&router, event(2, "desk:room:begin", "20")).await;
    // Without any directory evidence no categories are offered.
    assert!(begin.to_string().contains("No categories found"), "{begin}");
    // Legacy intake is untouched.
    route(&router, event(3, "desk:new", "42")).await;
    let mut submit = event(4, "desk:submit:3", "42");
    submit["options"] = json!({"subject":"Legacy","body":"private-marker"});
    let created = route(&router, submit).await;
    assert!(created.to_string().contains("Legacy"), "{created}");
    assert!(
        api.received_requests().await.unwrap().is_empty(),
        "legacy tickets never create channels"
    );
}

fn ready_archive() -> String {
    ready("12").replace(
        r#"{"id":"30","server_id":"10","name":"general","kind":"text"}"#,
        r#"{"id":"30","server_id":"10","name":"general","kind":"text"},
{"id":"70","server_id":"10","name":"Archive","kind":"category"}"#,
    )
}

async fn fed_router_archive(
    store: &Store,
    api: &MockServer,
) -> (Router, tokio::sync::mpsc::Sender<String>, ServerCache) {
    let app = config(Some(&api.uri()));
    let settings = Arc::new(config(None).servers.unwrap());
    let directory = settings.admins.directory.clone();
    let updates = feed_with_control(directory.clone(), &ready_archive()).await;
    let mut router = Router::new();
    tickets::register(
        &mut router,
        settings,
        store.pool(),
        Client::with_origin(app.base_url, app.token).unwrap(),
    )
    .unwrap();
    (router, updates, directory)
}

/// Setup including the archive destination and transcript export mode.
async fn configure_archive(router: &Router) {
    route(router, event(1, "desk:room:setup", "20")).await;
    let categories = route(router, event(2, "desk:room:begin", "20")).await;
    let cat_menu = categories["menus"][0]["id"].as_str().unwrap().to_owned();
    let roles = route(router, menu(3, &cat_menu, "20", "50")).await;
    let role_menu = roles["menus"][0]["id"].as_str().unwrap().to_owned();
    let summary = route(router, menu(4, &role_menu, "20", "60")).await;
    assert!(summary.to_string().contains("desk:confirm:4"), "{summary}");
    let picker = route(router, event(5, "desk:room:destination:4:0", "20")).await;
    let dest_menu = picker["menus"][0]["id"].as_str().unwrap().to_owned();
    assert_eq!(dest_menu, "desk:room:destination:5:0", "{picker}");
    let picked = route(router, menu(6, &dest_menu, "20", "70")).await;
    assert!(picked.to_string().contains("Archive"), "{picked}");
    let toggled = route(router, event(7, "desk:room:mode:6", "20")).await;
    assert!(
        toggled.to_string().contains("Text export enabled"),
        "{toggled}"
    );
    let confirmed = route(router, event(8, "desk:confirm:7", "20")).await;
    assert!(
        confirmed.to_string().contains("Ticket channels active"),
        "{confirmed}"
    );
}

async fn rev(store: &Store, id: &str) -> i64 {
    sqlx::query_scalar::<_, i64>("SELECT revision FROM ticket_channels WHERE ticket_id=$1")
        .bind(id)
        .fetch_one(&store.pool())
        .await
        .unwrap()
}

fn history() -> Value {
    json!([
        {"id":"951","channel_id":"900","content":"staff answer","author":{"id":"25"}},
        {"id":"950","channel_id":"900","content":"first reply","author":{"id":"42"}},
        {"id":"901","channel_id":"900","author":{"id":"77"}}
    ])
}

#[tokio::test]
async fn channel_ticket_tools_guests_transcript_and_delete() {
    let api = MockServer::start().await;
    mount_creation(&api).await;
    for (person, roles) in [
        ("25", vec!["60"]),
        ("26", vec!["60"]),
        ("42", vec![]),
        ("43", vec![]),
        ("46", vec![]),
    ] {
        Mock::given(method("GET"))
            .and(path(format!("/api/v1/servers/10/members/{person}")))
            .respond_with(ResponseTemplate::new(200).set_body_json(member_roles(person, &roles)))
            .mount(&api)
            .await;
    }
    Mock::given(method("PUT"))
        .and(path("/api/v1/channels/900/overwrites/42"))
        .respond_with(ResponseTemplate::new(204))
        .mount(&api)
        .await;
    Mock::given(method("PUT"))
        .and(path("/api/v1/channels/900/overwrites/43"))
        .respond_with(ResponseTemplate::new(204))
        .mount(&api)
        .await;
    Mock::given(method("PATCH"))
        .and(path("/api/v1/channels/900"))
        .respond_with(ResponseTemplate::new(204))
        .mount(&api)
        .await;
    Mock::given(method("DELETE"))
        .and(path("/api/v1/channels/900/overwrites/46"))
        .respond_with(ResponseTemplate::new(204))
        .mount(&api)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v1/channels/900/messages"))
        .and(wiremock::matchers::query_param_is_missing("before"))
        .respond_with(ResponseTemplate::new(200).set_body_json(history()))
        .mount(&api)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v1/channels/900/messages"))
        .and(wiremock::matchers::query_param("before", "901"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
        .mount(&api)
        .await;
    Mock::given(method("DELETE"))
        .and(path("/api/v1/channels/900"))
        .respond_with(ResponseTemplate::new(204))
        .mount(&api)
        .await;

    let store = Store::open("sqlite::memory:").await.unwrap();
    let (router, updates, directory) = fed_router_archive(&store, &api).await;
    configure_archive(&router).await;
    let opened = open_ticket(&router, 9).await;
    assert!(opened.to_string().contains("<#900>"), "{opened}");

    // Staff claims; the manage view offers every tool.
    let claimed = route(
        &router,
        inside(event(11, "desk:room:claim:9:1", "25"), "900"),
    )
    .await;
    assert!(claimed.to_string().contains("claimed"), "{claimed}");
    let manage = route(
        &router,
        inside(event(12, "desk:room:manage:9:2", "25"), "900"),
    )
    .await;
    for tool in [
        "desk:room:priority:9:2",
        "desk:room:notes:9:2",
        "desk:room:transfer:9:2",
        "desk:room:rename:9:2",
        "desk:room:addguest:9:2",
        "desk:room:removeguest:9:2",
        "desk:room:answer:9:2",
    ] {
        assert!(
            manage.to_string().contains(tool),
            "{tool} missing in {manage}"
        );
    }

    // Priority cycles and is refused to the requester.
    let priority = route(
        &router,
        inside(event(13, "desk:room:priority:9:2", "25"), "900"),
    )
    .await;
    assert!(priority.to_string().contains("High"), "{priority}");
    let own = route(
        &router,
        inside(event(14, "desk:room:priority:9:3", "42"), "900"),
    )
    .await;
    assert!(own.to_string().contains("Access unavailable"), "{own}");

    // Notes are saved for staff and never leak into channel payloads.
    let note_form = route(
        &router,
        inside(event(15, "desk:room:noteadd:9:3", "25"), "900"),
    )
    .await;
    assert!(note_form.get("form").is_some(), "{note_form}");
    let mut note = event(16, "desk:submit:15", "25");
    note["channel_id"] = json!("900");
    note["options"] = json!({"note":"internal-secret-note"});
    let saved = route(&router, note).await;
    assert!(saved.to_string().contains("Note saved"), "{saved}");
    let notes = route(
        &router,
        inside(event(17, "desk:room:notes:9:3", "25"), "900"),
    )
    .await;
    assert!(
        notes.to_string().contains("internal-secret-note"),
        "{notes}"
    );

    // Transfer requires a fresh staff-role holder; the requester is refused.
    route(
        &router,
        inside(event(18, "desk:room:transfer:9:3", "25"), "900"),
    )
    .await;
    let mut bad = event(19, "desk:submit:18", "25");
    bad["channel_id"] = json!("900");
    bad["options"] = json!({"person":"42"});
    let refused = route(&router, bad).await;
    assert!(refused.to_string().contains("Invalid target"), "{refused}");
    route(
        &router,
        inside(event(20, "desk:room:transfer:9:3", "25"), "900"),
    )
    .await;
    let mut good = event(21, "desk:submit:20", "25");
    good["channel_id"] = json!("900");
    good["options"] = json!({"person":"26"});
    let review = route(&router, good).await;
    assert!(review.to_string().contains("desk:confirm:21"), "{review}");
    let moved = route(&router, inside(event(22, "desk:confirm:21", "25"), "900")).await;
    assert!(moved.to_string().contains("transferred"), "{moved}");
    // A stale confirmation nonce cannot be replayed.
    let replay = route(&router, inside(event(23, "desk:confirm:21", "25"), "900")).await;
    assert!(replay.to_string().contains("Refresh required"), "{replay}");

    // Rename as the assigned staff member.
    let mut revision = rev(&store, "9").await;
    route(
        &router,
        inside(
            event(24, &format!("desk:room:rename:9:{revision}"), "26"),
            "900",
        ),
    )
    .await;
    let mut rename = event(25, "desk:submit:24", "26");
    rename["channel_id"] = json!("900");
    rename["options"] = json!({"slug":"case-one"});
    let renamed = route(&router, rename).await;
    assert!(renamed.to_string().contains("renamed"), "{renamed}");
    let rename_requests = api
        .received_requests()
        .await
        .unwrap()
        .iter()
        .filter(|r| r.url.path() == "/api/v1/channels/900" && r.method.as_str() == "PATCH")
        .count();
    assert!(rename_requests >= 1, "rename must PATCH the channel");

    // Guests: staff members cannot be invited; member 43 can.
    revision = rev(&store, "9").await;
    route(
        &router,
        inside(
            event(26, &format!("desk:room:addguest:9:{revision}"), "26"),
            "900",
        ),
    )
    .await;
    let mut staff_guest = event(27, "desk:submit:26", "26");
    staff_guest["channel_id"] = json!("900");
    staff_guest["options"] = json!({"person":"25"});
    let refused = route(&router, staff_guest).await;
    assert!(refused.to_string().contains("Invalid target"), "{refused}");
    route(
        &router,
        inside(
            event(28, &format!("desk:room:addguest:9:{revision}"), "26"),
            "900",
        ),
    )
    .await;
    let mut add = event(29, "desk:submit:28", "26");
    add["channel_id"] = json!("900");
    add["options"] = json!({"person":"43"});
    let confirm = route(&router, add).await;
    assert!(confirm.to_string().contains("desk:confirm:29"), "{confirm}");
    let invited = route(&router, inside(event(30, "desk:confirm:29", "26"), "900")).await;
    assert!(invited.to_string().contains("invited"), "{invited}");
    let guest: Option<String> = sqlx::query_scalar(
        "SELECT person FROM ticket_channel_guests WHERE ticket_id='9' AND person='43'",
    )
    .fetch_optional(&store.pool())
    .await
    .unwrap();
    assert_eq!(guest.as_deref(), Some("43"));

    // Removing a member who was never invited is refused with zero writes.
    revision = rev(&store, "9").await;
    route(
        &router,
        inside(
            event(70, &format!("desk:room:removeguest:9:{revision}"), "26"),
            "900",
        ),
    )
    .await;
    let mut never = event(71, "desk:submit:70", "26");
    never["channel_id"] = json!("900");
    never["options"] = json!({"person":"44"});
    let refused = route(&router, never).await;
    assert!(refused.to_string().contains("Invalid target"), "{refused}");

    // A member whose evidence is hidden (no mock: 404) is refused closed.
    route(
        &router,
        inside(
            event(72, &format!("desk:room:addguest:9:{revision}"), "26"),
            "900",
        ),
    )
    .await;
    let mut hidden = event(73, "desk:submit:72", "26");
    hidden["channel_id"] = json!("900");
    hidden["options"] = json!({"person":"45"});
    let refused = route(&router, hidden).await;
    assert!(refused.to_string().contains("Invalid target"), "{refused}");
    let stray = api
        .received_requests()
        .await
        .unwrap()
        .iter()
        .filter(|r| {
            r.url.path().contains("overwrites/44") || r.url.path().contains("overwrites/45")
        })
        .count();
    assert_eq!(stray, 0, "refused targets must not produce writes");

    // Inviting then removing guest 46 exercises the full round trip; the
    // removal delete targets only the recorded participant. The first invite
    // overwrite fails once, so the idempotent retry completes it.
    Mock::given(method("PUT"))
        .and(path("/api/v1/channels/900/overwrites/46"))
        .respond_with(ResponseTemplate::new(500))
        .up_to_n_times(1)
        .mount(&api)
        .await;
    Mock::given(method("PUT"))
        .and(path("/api/v1/channels/900/overwrites/46"))
        .respond_with(ResponseTemplate::new(204))
        .mount(&api)
        .await;
    route(
        &router,
        inside(
            event(74, &format!("desk:room:addguest:9:{revision}"), "26"),
            "900",
        ),
    )
    .await;
    let mut add46 = event(75, "desk:submit:74", "26");
    add46["channel_id"] = json!("900");
    add46["options"] = json!({"person":"46"});
    let confirm = route(&router, add46).await;
    assert!(confirm.to_string().contains("desk:confirm:75"), "{confirm}");
    let failed = route(&router, inside(event(76, "desk:confirm:75", "26"), "900")).await;
    assert!(failed.to_string().contains("not confirmed"), "{failed}");
    let missing: Option<String> = sqlx::query_scalar(
        "SELECT person FROM ticket_channel_guests WHERE ticket_id='9' AND person='46'",
    )
    .fetch_optional(&store.pool())
    .await
    .unwrap();
    assert_eq!(missing, None, "no guest record before a confirmed write");
    // The retry re-validates actor and target, then completes idempotently.
    sqlx::query("UPDATE ticket_channels SET updated_at=updated_at-100 WHERE ticket_id='9'")
        .execute(&store.pool())
        .await
        .unwrap();
    revision = rev(&store, "9").await;
    let retried = route(
        &router,
        inside(
            event(80, &format!("desk:room:retry:9:{revision}"), "26"),
            "900",
        ),
    )
    .await;
    assert!(retried.to_string().contains("invited"), "{retried}");
    let listed: Option<String> = sqlx::query_scalar(
        "SELECT person FROM ticket_channel_guests WHERE ticket_id='9' AND person='46'",
    )
    .fetch_optional(&store.pool())
    .await
    .unwrap();
    assert_eq!(listed.as_deref(), Some("46"));
    revision = rev(&store, "9").await;
    route(
        &router,
        inside(
            event(77, &format!("desk:room:removeguest:9:{revision}"), "26"),
            "900",
        ),
    )
    .await;
    let mut remove46 = event(78, "desk:submit:77", "26");
    remove46["channel_id"] = json!("900");
    remove46["options"] = json!({"person":"46"});
    let confirm = route(&router, remove46).await;
    assert!(confirm.to_string().contains("desk:confirm:78"), "{confirm}");
    let removed = route(&router, inside(event(79, "desk:confirm:78", "26"), "900")).await;
    assert!(removed.to_string().contains("removed"), "{removed}");
    let gone: Option<String> = sqlx::query_scalar(
        "SELECT person FROM ticket_channel_guests WHERE ticket_id='9' AND person='46'",
    )
    .fetch_optional(&store.pool())
    .await
    .unwrap();
    assert_eq!(gone, None, "the guest record is removed in the transaction");
    let delete46 = api
        .received_requests()
        .await
        .unwrap()
        .iter()
        .filter(|r| {
            r.method.as_str() == "DELETE" && r.url.path() == "/api/v1/channels/900/overwrites/46"
        })
        .count();
    assert_eq!(delete46, 1, "exactly one overwrite delete for the guest");

    // A published FAQ answer is previewed, confirmed and posted once in the room.
    Mock::given(method("POST"))
        .and(path("/api/v1/channels/900/messages"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({"id":"952","channel_id":"900"})),
        )
        .mount(&api)
        .await;
    sqlx::query(
        "INSERT INTO server_faq(server_id,article,revision,title,answer,published) VALUES ('10','a1',1,'Hours','We answer within a day',1)",
    )
    .execute(&store.pool())
    .await
    .unwrap();
    revision = rev(&store, "9").await;
    let answers = route(
        &router,
        inside(
            event(61, &format!("desk:room:answer:9:{revision}"), "26"),
            "900",
        ),
    )
    .await;
    let answer_menu = answers["menus"][0]["id"].as_str().unwrap().to_owned();
    let preview = route(&router, {
        let mut pick = menu(62, &answer_menu, "26", "a1");
        pick["channel_id"] = json!("900");
        pick
    })
    .await;
    assert!(
        preview.to_string().contains("We answer within a day"),
        "{preview}"
    );
    let posted = route(&router, inside(event(63, "desk:confirm:62", "26"), "900")).await;
    assert!(posted.to_string().contains("posted"), "{posted}");
    let answer_posts = api
        .received_requests()
        .await
        .unwrap()
        .iter()
        .filter(|r| {
            r.url.path() == "/api/v1/channels/900/messages"
                && r.method.as_str() == "POST"
                && String::from_utf8_lossy(&r.body).contains("We answer within a day")
        })
        .count();
    assert_eq!(answer_posts, 1, "the saved answer is posted exactly once");

    // Close as staff: the guest overwrite follows the same lifecycle rule.
    revision = rev(&store, "9").await;
    route(
        &router,
        inside(
            event(31, &format!("desk:room:close:9:{revision}"), "26"),
            "900",
        ),
    )
    .await;
    let mut reason = event(32, "desk:submit:31", "26");
    reason["channel_id"] = json!("900");
    reason["options"] = json!({"reason":"Done"});
    route(&router, reason).await;
    route(&router, inside(event(33, "desk:confirm:32", "26"), "900")).await;
    let (state, _, _, _) = room_row(&store, "9").await;
    assert_eq!(state, "closed");
    let guest_readonly = api
        .received_requests()
        .await
        .unwrap()
        .iter()
        .filter(|r| r.url.path() == "/api/v1/channels/900/overwrites/43")
        .any(|r| String::from_utf8_lossy(&r.body).contains("\"deny\":\"2048\""));
    assert!(guest_readonly, "guests must lose write access on close");

    // Archive creates the private entry channel with exactly the staff rules.
    revision = rev(&store, "9").await;
    route(
        &router,
        inside(
            event(34, &format!("desk:room:archive:9:{revision}"), "26"),
            "900",
        ),
    )
    .await;
    Mock::given(method("POST"))
        .and(path("/api/v1/servers/10/channels"))
        .respond_with(ResponseTemplate::new(201).set_body_json(
            json!({"id":"910","server_id":"10","parent_id":"70","kind":"text","overwrites":[
                {"target":"10","member":false,"allow":"0","deny":"1024"},
                {"target":"60","member":false,"allow":"68608","deny":"0"},
                {"target":"77","member":true,"allow":"68608","deny":"0"}
            ]}),
        ))
        .expect(1)
        .mount(&api)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/v1/channels/910/messages"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({"id":"911","channel_id":"910"})),
        )
        .mount(&api)
        .await;
    route(&router, inside(event(35, "desk:confirm:34", "26"), "900")).await;
    let (state, _, _, _) = room_row(&store, "9").await;
    assert_eq!(state, "archived");
    tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            let found = api
                .received_requests()
                .await
                .unwrap()
                .iter()
                .filter(|r| {
                    r.url.path() == "/api/v1/servers/10/channels"
                        && String::from_utf8_lossy(&r.body).contains("closed-0001")
                })
                .count();
            if found > 0 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    let entry_body = api
        .received_requests()
        .await
        .unwrap()
        .iter()
        .find(|r| {
            r.url.path() == "/api/v1/servers/10/channels"
                && String::from_utf8_lossy(&r.body).contains("closed-0001")
        })
        .map(|r| serde_json::from_slice::<Value>(&r.body).unwrap())
        .unwrap();
    assert_eq!(entry_body["parent_id"], json!("70"), "{entry_body}");
    let targets = entry_body["overwrites"]
        .as_array()
        .unwrap()
        .iter()
        .map(|rule| rule["target"].as_str().unwrap().to_owned())
        .collect::<Vec<_>>();
    assert_eq!(
        targets,
        ["10", "60", "77"],
        "entry must be staff-only: {entry_body}"
    );

    // The archive entry is persisted by the background task before export.
    tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            let entry: Option<String> = sqlx::query_scalar(
                "SELECT archive_channel FROM ticket_channels WHERE ticket_id='9'",
            )
            .fetch_one(&store.pool())
            .await
            .unwrap();
            if entry.as_deref().is_some_and(|e| e != "pending") {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("archive entry must be persisted");

    // The entry is not yet in the snapshot: export must refuse before any
    // upload because the destination rules cannot be verified.
    revision = rev(&store, "9").await;
    let early = route(
        &router,
        inside(
            event(36, &format!("desk:room:export:9:{revision}"), "25"),
            "900",
        ),
    )
    .await;
    assert!(
        early.to_string().contains("refused") || early.to_string().contains("unavailable"),
        "{early}"
    );
    assert!(
        api.received_requests()
            .await
            .unwrap()
            .iter()
            .all(|r| !r.url.path().contains("files")),
        "no upload may happen before the destination is verified"
    );

    // A real SERVER_UPDATE carries the entry channel with the exact staff
    // rules; the export verification reads the live snapshot.
    updates
        .send(
            json!({"t":"SERVER_UPDATE","d":{
                "id":"10","name":"Fixture",
                "channels":[
                    {"id":"50","server_id":"10","name":"Tickets","kind":"category"},
                    {"id":"30","server_id":"10","name":"general","kind":"text"},
                    {"id":"70","server_id":"10","name":"Archive","kind":"category"},
                    {"id":"910","server_id":"10","name":"closed-0001","kind":"text","parent_id":"70","overwrites":[
                        {"target":"10","member":false,"allow":"0","deny":"1024"},
                        {"target":"60","member":false,"allow":"68608","deny":"0"},
                        {"target":"77","member":true,"allow":"68608","deny":"0"}
                    ]}
                ],
                "roles":[
                    {"id":"10","server_id":"10","name":"everyone","permissions":"1024"},
                    {"id":"60","server_id":"10","name":"Support","permissions":"0"},
                    {"id":"62","server_id":"10","name":"Bot","permissions":"12"}],
                "members":[{"user":{"id":"77","bot":true},"server_id":"10","roles":["62"]}]
            }})
            .to_string(),
        )
        .await
        .unwrap();
    timeout(Duration::from_secs(3), async {
        loop {
            let visible = directory
                .server(&torero::ids::ServerId::parse("10").unwrap())
                .and_then(|server| {
                    server
                        .channel_ids()
                        .map(|ids| ids.iter().any(|id| id.as_str() == "910"))
                })
                .unwrap_or(false);
            if visible {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("the cache must ingest the SERVER_UPDATE");

    // Export produces exactly one upload and records the receipt once.
    revision = rev(&store, "9").await;
    Mock::given(method("POST"))
        .and(path("/api/v1/channels/910/files"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"id":"920"})))
        .mount(&api)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v1/channels/910/messages"))
        .and(wiremock::matchers::query_param("around", "911"))
        .respond_with(ResponseTemplate::new(200).set_body_json(
            json!([{"id":"911","channel_id":"910","content":"transcript","author":{"id":"77"}}]),
        ))
        .mount(&api)
        .await;
    let exported = route(
        &router,
        inside(
            event(37, &format!("desk:room:export:9:{revision}"), "25"),
            "900",
        ),
    )
    .await;
    let text = exported.to_string();
    assert!(
        text.contains("exported") || text.contains("in progress"),
        "{exported}"
    );
    timeout(Duration::from_secs(3), async {
        loop {
            let done: Option<String> =
                sqlx::query_scalar("SELECT exported FROM ticket_channels WHERE ticket_id='9'")
                    .fetch_one(&store.pool())
                    .await
                    .unwrap();
            if done.is_some() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("export must be recorded");
    let receipt: Option<String> =
        sqlx::query_scalar("SELECT exported FROM ticket_channels WHERE ticket_id='9'")
            .fetch_one(&store.pool())
            .await
            .unwrap();
    assert!(receipt.is_some(), "export receipt must be recorded");
    assert_eq!(receipt.as_deref(), Some("911"), "{receipt:?}");
    let uploads = api
        .received_requests()
        .await
        .unwrap()
        .iter()
        .filter(|r| r.url.path() == "/api/v1/channels/910/files" && r.method.as_str() == "POST")
        .count();
    assert_eq!(uploads, 1, "exactly one upload may happen");

    // A repeated export click is a no-op notice, never a second upload.
    revision = rev(&store, "9").await;
    let again = route(
        &router,
        inside(
            event(64, &format!("desk:room:export:9:{revision}"), "25"),
            "900",
        ),
    )
    .await;
    assert!(again.to_string().contains("already exported"), "{again}");
    let uploads = api
        .received_requests()
        .await
        .unwrap()
        .iter()
        .filter(|r| r.url.path() == "/api/v1/channels/910/files" && r.method.as_str() == "POST")
        .count();
    assert_eq!(uploads, 1, "no duplicate upload may happen");
    let transcript: String =
        sqlx::query_scalar("SELECT transcript FROM ticket_channels WHERE ticket_id='9'")
            .fetch_one(&store.pool())
            .await
            .unwrap();
    assert!(transcript.contains("first reply"), "{transcript}");
    assert!(transcript.contains("staff answer"), "{transcript}");
    assert!(transcript.contains("Done"), "{transcript}");
    assert!(
        !transcript.contains("internal-secret-note"),
        "notes never enter the transcript: {transcript}"
    );

    // Deletion refuses a changed history: tamper the stored snapshot.
    sqlx::query("UPDATE ticket_channels SET transcript='corrupted' WHERE ticket_id='9'")
        .execute(&store.pool())
        .await
        .unwrap();
    revision = rev(&store, "9").await;
    let ask = route(
        &router,
        inside(
            event(37, &format!("desk:room:delete:9:{revision}"), "20"),
            "900",
        ),
    )
    .await;
    assert!(ask.to_string().contains("permanently"), "{ask}");
    let refused = route(&router, inside(event(38, "desk:confirm:37", "20"), "900")).await;
    assert!(refused.to_string().contains("refused"), "{refused}");
    let deletes = api
        .received_requests()
        .await
        .unwrap()
        .iter()
        .filter(|r| r.method.as_str() == "DELETE" && r.url.path() == "/api/v1/channels/900")
        .count();
    assert_eq!(deletes, 0, "a mismatched history must never delete");

    // With the verified snapshot restored, deletion removes the channel and
    // keeps the row with its export so the staff role stays reserved.
    sqlx::query("UPDATE ticket_channels SET transcript=$1 WHERE ticket_id='9'")
        .bind(&transcript)
        .execute(&store.pool())
        .await
        .unwrap();
    revision = rev(&store, "9").await;
    route(
        &router,
        inside(
            event(39, &format!("desk:room:delete:9:{revision}"), "20"),
            "900",
        ),
    )
    .await;
    let deleted = route(&router, inside(event(40, "desk:confirm:39", "20"), "900")).await;
    assert!(deleted.to_string().contains("deleted"), "{deleted}");
    let (state, _, _, _) = room_row(&store, "9").await;
    assert_eq!(state, "removed");

    // No channel payload ever carried the internal note.
    for request in api.received_requests().await.unwrap() {
        let body = String::from_utf8_lossy(&request.body);
        assert!(
            !body.contains("internal-secret-note"),
            "note leaked to {}: {body}",
            request.url.path()
        );
    }
}

#[tokio::test]
async fn source_mode_export_uses_archived_requester_deny_and_never_deletes() {
    let api = MockServer::start().await;
    mount_creation(&api).await;
    for (person, roles) in [("25", vec!["60"]), ("42", vec![])] {
        Mock::given(method("GET"))
            .and(path(format!("/api/v1/servers/10/members/{person}")))
            .respond_with(ResponseTemplate::new(200).set_body_json(member_roles(person, &roles)))
            .mount(&api)
            .await;
    }
    Mock::given(method("PUT"))
        .and(path("/api/v1/channels/900/overwrites/42"))
        .respond_with(ResponseTemplate::new(204))
        .mount(&api)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v1/channels/900/messages"))
        .and(wiremock::matchers::query_param_is_missing("before"))
        .respond_with(ResponseTemplate::new(200).set_body_json(history()))
        .mount(&api)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v1/channels/900/messages"))
        .and(wiremock::matchers::query_param("before", "901"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
        .mount(&api)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/v1/channels/900/files"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"id":"920"})))
        .expect(1)
        .mount(&api)
        .await;
    // The transcript receipt message shares the panel path; the panel mock is
    // exhausted after its single post, so this catch-all takes over.
    Mock::given(method("POST"))
        .and(path("/api/v1/channels/900/messages"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({"id":"921","channel_id":"900"})),
        )
        .mount(&api)
        .await;

    let store = Store::open("sqlite::memory:").await.unwrap();
    let (router, updates, directory) = fed_router_archive(&store, &api).await;

    // Setup with transcript export but no archive destination: retain mode.
    route(&router, event(1, "desk:room:setup", "20")).await;
    let categories = route(&router, event(2, "desk:room:begin", "20")).await;
    let cat_menu = categories["menus"][0]["id"].as_str().unwrap().to_owned();
    let roles = route(&router, menu(3, &cat_menu, "20", "50")).await;
    let role_menu = roles["menus"][0]["id"].as_str().unwrap().to_owned();
    let summary = route(&router, menu(4, &role_menu, "20", "60")).await;
    assert!(summary.to_string().contains("desk:confirm:4"), "{summary}");
    let toggled = route(&router, event(5, "desk:room:mode:4", "20")).await;
    assert!(
        toggled.to_string().contains("Text export enabled"),
        "{toggled}"
    );
    let confirmed = route(&router, event(6, "desk:confirm:5", "20")).await;
    assert!(
        confirmed.to_string().contains("Ticket channels active"),
        "{confirmed}"
    );

    let opened = open_ticket(&router, 9).await;
    assert!(opened.to_string().contains("<#900>"), "{opened}");
    route(
        &router,
        inside(event(11, "desk:room:claim:9:1", "25"), "900"),
    )
    .await;
    let mut revision = rev(&store, "9").await;
    route(
        &router,
        inside(
            event(31, &format!("desk:room:close:9:{revision}"), "25"),
            "900",
        ),
    )
    .await;
    let mut reason = event(32, "desk:submit:31", "25");
    reason["channel_id"] = json!("900");
    reason["options"] = json!({"reason":"Done"});
    route(&router, reason).await;
    route(&router, inside(event(33, "desk:confirm:32", "25"), "900")).await;
    revision = rev(&store, "9").await;
    route(
        &router,
        inside(
            event(34, &format!("desk:room:archive:9:{revision}"), "25"),
            "900",
        ),
    )
    .await;
    route(&router, inside(event(35, "desk:confirm:34", "25"), "900")).await;
    let (state, _, _, _) = room_row(&store, "9").await;
    assert_eq!(state, "archived");
    let entry: Option<String> =
        sqlx::query_scalar("SELECT archive_channel FROM ticket_channels WHERE ticket_id='9'")
            .fetch_one(&store.pool())
            .await
            .unwrap();
    assert!(entry.is_none(), "no entry is created in source mode");

    // The requester deny is part of the live snapshot evidence: export to the
    // archived channel itself is only verified with every member deny exact.
    updates
        .send(
            json!({"t":"SERVER_UPDATE","d":{
                "id":"10","name":"Fixture",
                "channels":[
                    {"id":"50","server_id":"10","name":"Tickets","kind":"category"},
                    {"id":"30","server_id":"10","name":"general","kind":"text"},
                    {"id":"70","server_id":"10","name":"Archive","kind":"category"},
                    {"id":"900","server_id":"10","name":"case-0001","kind":"text","parent_id":"50","overwrites":[
                        {"target":"10","member":false,"allow":"0","deny":"1024"},
                        {"target":"60","member":false,"allow":"68608","deny":"0"},
                        {"target":"77","member":true,"allow":"68608","deny":"0"},
                        {"target":"42","member":true,"allow":"0","deny":"3072"}
                    ]}
                ],
                "roles":[
                    {"id":"10","server_id":"10","name":"everyone","permissions":"1024"},
                    {"id":"60","server_id":"10","name":"Support","permissions":"0"},
                    {"id":"62","server_id":"10","name":"Bot","permissions":"12"}],
                "members":[{"user":{"id":"77","bot":true},"server_id":"10","roles":["62"]}]
            }})
            .to_string(),
        )
        .await
        .unwrap();
    timeout(Duration::from_secs(3), async {
        loop {
            let ready = directory
                .server(&torero::ids::ServerId::parse("10").unwrap())
                .is_some_and(|server| {
                    server
                        .channel_description(&MatadorId::parse("900").unwrap())
                        .is_some_and(|description| description.parent_id.is_some())
                });
            if ready {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("the cache must ingest the SERVER_UPDATE");

    // Export uploads exactly once to the source channel and is recorded.
    revision = rev(&store, "9").await;
    let exported = route(
        &router,
        inside(
            event(37, &format!("desk:room:export:9:{revision}"), "25"),
            "900",
        ),
    )
    .await;
    let text = exported.to_string();
    assert!(
        text.contains("exported") || text.contains("in progress"),
        "{exported}"
    );
    timeout(Duration::from_secs(3), async {
        loop {
            let done: Option<String> =
                sqlx::query_scalar("SELECT exported FROM ticket_channels WHERE ticket_id='9'")
                    .fetch_one(&store.pool())
                    .await
                    .unwrap();
            if done.is_some() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("export must be recorded");
    let uploads = api
        .received_requests()
        .await
        .unwrap()
        .iter()
        .filter(|r| r.url.path() == "/api/v1/channels/900/files")
        .count();
    assert_eq!(uploads, 1, "exactly one upload to the source channel");

    // No deletion is offered or attempted in source mode.
    let manage = route(
        &router,
        inside(event(64, "desk:room:manage:9:2", "25"), "900"),
    )
    .await;
    assert!(
        !manage.to_string().contains("desk:room:delete"),
        "delete must stay unavailable without a distinct entry: {manage}"
    );
    assert!(
        api.received_requests()
            .await
            .unwrap()
            .iter()
            .all(|r| r.method.as_str() != "DELETE" || !r.url.path().ends_with("/channels/900")),
        "no channel delete may ever be attempted"
    );
}

fn ready_owner() -> String {
    ready_archive().replace(r#"name":"Fixture"#, r#"name":"Fixture","owner_id":"20"#)
}

async fn fed_router_owner(
    store: &Store,
    api: &MockServer,
) -> (Router, tokio::sync::mpsc::Sender<String>, ServerCache) {
    let app = config(Some(&api.uri()));
    let settings = Arc::new(config(None).servers.unwrap());
    let directory = settings.admins.directory.clone();
    let updates = feed_with_control(directory.clone(), &ready_owner()).await;
    let mut router = Router::new();
    tickets::register(
        &mut router,
        settings,
        store.pool(),
        Client::with_origin(app.base_url, app.token).unwrap(),
    )
    .unwrap();
    (router, updates, directory)
}

async fn schedule_of(store: &Store, id: &str) -> (Option<i64>, Option<i64>) {
    sqlx::query_as::<_, (Option<i64>, Option<i64>)>(
        "SELECT delete_after,cleanup_next FROM ticket_channels WHERE ticket_id=$1",
    )
    .bind(id)
    .fetch_one(&store.pool())
    .await
    .unwrap()
}

#[tokio::test]
async fn retention_setup_close_arms_and_staff_reopen_cancels() {
    let api = MockServer::start().await;
    mount_creation(&api).await;
    Mock::given(method("PUT"))
        .and(path("/api/v1/channels/900/overwrites/42"))
        .respond_with(ResponseTemplate::new(204))
        .mount(&api)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v1/servers/10/members/25"))
        .respond_with(ResponseTemplate::new(200).set_body_json(member_roles("25", &["60"])))
        .mount(&api)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v1/servers/10/members/42"))
        .respond_with(ResponseTemplate::new(200).set_body_json(member_roles("42", &[])))
        .mount(&api)
        .await;

    let store = Store::open("sqlite::memory:").await.unwrap();
    let (router, _updates, _directory) = fed_router_owner(&store, &api).await;

    // Setup with archive destination, transcript export, then arm a one-hour
    // deletion timer as the authenticated owner.
    route(&router, event(1, "desk:room:setup", "20")).await;
    let categories = route(&router, event(2, "desk:room:begin", "20")).await;
    let cat_menu = categories["menus"][0]["id"].as_str().unwrap().to_owned();
    let roles = route(&router, menu(3, &cat_menu, "20", "50")).await;
    let role_menu = roles["menus"][0]["id"].as_str().unwrap().to_owned();
    let summary = route(&router, menu(4, &role_menu, "20", "60")).await;
    assert!(summary.to_string().contains("desk:confirm:4"), "{summary}");
    let picker = route(&router, event(5, "desk:room:destination:4:0", "20")).await;
    let dest_menu = picker["menus"][0]["id"].as_str().unwrap().to_owned();
    let picked = route(&router, menu(6, &dest_menu, "20", "70")).await;
    assert!(picked.to_string().contains("Archive"), "{picked}");
    let toggled = route(&router, event(7, "desk:room:mode:6", "20")).await;
    assert!(
        toggled.to_string().contains("Text export enabled"),
        "{toggled}"
    );
    let armed = route(&router, event(8, "desk:room:retention:7:1", "20")).await;
    let armed_text = armed.to_string();
    assert!(armed_text.contains("1 hour after closing"), "{armed_text}");
    assert!(
        armed_text.contains("deleted after verified text export"),
        "armed summary must carry the loss warning: {armed_text}"
    );
    let confirmed = route(&router, event(9, "desk:confirm:8", "20")).await;
    assert!(
        confirmed.to_string().contains("Ticket channels active"),
        "{confirmed}"
    );
    let template: String =
        sqlx::query_scalar("SELECT template FROM support_desks WHERE server_id=10")
            .fetch_one(&store.pool())
            .await
            .unwrap();
    assert!(template.contains("\"hours\":1"), "{template}");

    // Open and close: the row is armed for deletion one hour out.
    let opened = open_ticket(&router, 10).await;
    assert!(opened.to_string().contains("<#900>"), "{opened}");
    let close_form = route(
        &router,
        inside(event(11, "desk:room:close:10:1", "25"), "900"),
    )
    .await;
    assert!(close_form.get("form").is_some(), "{close_form}");
    let mut reason = event(12, "desk:submit:11", "25");
    reason["channel_id"] = json!("900");
    reason["options"] = json!({"reason":"done"});
    let confirm = route(&router, reason).await;
    let confirm_text = confirm.to_string();
    assert!(
        confirm_text.contains("Automatic removal") && confirm_text.contains("attachments are lost"),
        "armed close confirmation must disclose the timer: {confirm_text}"
    );
    route(&router, inside(event(13, "desk:confirm:12", "25"), "900")).await;
    tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            let (state, _, _, _) = room_row(&store, "10").await;
            if state == "closed" {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    let (delete_after, cleanup_next) = schedule_of(&store, "10").await;
    let delete_after = delete_after.expect("close must arm the deletion timer");
    let now = crate::app::session::now();
    assert!(
        (delete_after - now - 3600).abs() < 30,
        "timer must be one hour out: {delete_after} vs {now}"
    );
    assert_eq!(
        cleanup_next,
        Some(delete_after),
        "sweep key must track the deadline"
    );

    // The requester cannot reopen; staff can, and reopening disarms the timer.
    let revision = rev(&store, "10").await;
    let denied = route(
        &router,
        inside(
            event(14, &format!("desk:room:reopen:10:{revision}"), "42"),
            "900",
        ),
    )
    .await;
    assert!(
        denied.to_string().contains("Access unavailable"),
        "{denied}"
    );
    let reopened = route(
        &router,
        inside(
            event(15, &format!("desk:room:reopen:10:{revision}"), "25"),
            "900",
        ),
    )
    .await;
    assert!(reopened.to_string().contains("open"), "{reopened}");
    tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            let (state, _, _, _) = room_row(&store, "10").await;
            if state == "open" {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    assert_eq!(
        schedule_of(&store, "10").await,
        (None, None),
        "reopening must cancel the deletion schedule"
    );
}

#[tokio::test]
async fn retention_menu_selects_and_rejects_invalid_delays() {
    let store = Store::open("sqlite::memory:").await.unwrap();
    let api = MockServer::start().await;
    let (router, _tx, _cache) = fed_router_owner(&store, &api).await;

    // Walk room setup to the summary card with transcript + separate archive category.
    let cats = route(&router, event(1, "desk:room:begin", "20")).await;
    let cat_menu = cats["menus"][0]["id"].as_str().unwrap().to_owned();
    let roles = route(&router, menu(2, &cat_menu, "20", "50")).await;
    let role_menu = roles["menus"][0]["id"].as_str().unwrap().to_owned();
    let summary = route(&router, menu(3, &role_menu, "20", "60")).await;
    let _mode = route(&router, event(4, "desk:room:mode:3", "20")).await;
    let dest = route(&router, event(5, "desk:room:destination:4:0", "20")).await;
    let dest_menu = dest["menus"][0]["id"].as_str().unwrap().to_owned();
    let archive_id = dest["menus"][0]["choices"][0]["value"]
        .as_str()
        .unwrap()
        .to_owned();
    let enabled = route(&router, menu(6, &dest_menu, "20", &archive_id)).await;

    // Summary uses a native menu for automatic removal instead of a button row.
    let menu_id = enabled["menus"][0]["id"].as_str().unwrap_or("");
    assert_eq!(menu_id, "desk:room:retention:6", "{enabled}");
    assert!(!summary.to_string().contains("Removal: 1 day"));

    // Invalid menu value is rejected without crashing or mutating.
    let stale = route(&router, menu(7, "desk:room:retention:6", "20", "99")).await;
    assert!(stale.to_string().contains("Refresh required"), "{stale}");

    // Valid menu value ("24") updates the summary to 1 day after closing.
    let updated = route(&router, menu(8, "desk:room:retention:6", "20", "24")).await;
    assert!(
        updated.to_string().contains("1 day after closing"),
        "{updated}"
    );
}

#[tokio::test]
async fn ticket_panel_color_footer_and_localized_keywords_round_trip() {
    let store = Store::open("sqlite::memory:").await.unwrap();
    let api = MockServer::start().await;
    let (router, _tx, _cache) = fed_router_owner(&store, &api).await;

    // Invalid color is rejected with a back button to ticket settings.
    let color_form = route(&router, event(1, "desk:edit:color", "20")).await;
    assert_eq!(color_form["form"]["id"], "desk:submit:1");
    let mut bad_color = event(2, "desk:submit:1", "20");
    bad_color["kind"] = json!("form");
    bad_color["options"] = json!({"value": "not-a-color"});
    let rejected = route(&router, bad_color).await;
    assert_eq!(rejected["cards"][0]["title"], "Check the color");
    assert!(rejected.to_string().contains("desk:settings"));

    // Valid hex color saves and appears in settings and preview.
    route(&router, event(3, "desk:edit:color", "20")).await;
    let mut good_color = event(4, "desk:submit:3", "20");
    good_color["kind"] = json!("form");
    good_color["options"] = json!({"value": "#8A7CFF"});
    let saved = route(&router, good_color).await;
    assert!(saved.to_string().contains("#8a7cff"), "{saved}");

    // Empty color submission does not wipe the saved color.
    route(&router, event(5, "desk:edit:color", "20")).await;
    let mut empty_color = event(6, "desk:submit:5", "20");
    empty_color["kind"] = json!("form");
    empty_color["options"] = json!({"value": "   "});
    let rejected_empty = route(&router, empty_color).await;
    assert_eq!(rejected_empty["cards"][0]["title"], "Check the color");
    let preview = route(&router, event(7, "desk:edit:preview", "20")).await;
    assert_eq!(preview["cards"][0]["color"], "#8a7cff", "{preview}");

    // Custom footer appears on the header card while keeping the security warning on the menu card.
    route(&router, event(8, "desk:edit:footer", "20")).await;
    let mut footer_submit = event(9, "desk:submit:8", "20");
    footer_submit["kind"] = json!("form");
    footer_submit["options"] = json!({"footer": "Staff replies within 24h."});
    route(&router, footer_submit).await;
    let mut preview_ev = event(10, "desk:edit:preview", "20");
    preview_ev["permissions"] = json!("1");
    let preview = route(&router, preview_ev).await;
    assert_eq!(
        preview["cards"][0]["footer"], "Staff replies within 24h.",
        "{preview}"
    );
    assert_eq!(
        preview["cards"][1]["footer"], "Never share passwords or access codes.",
        "{preview}"
    );

    // Publishing from preview returns the public panel with custom color, footer, and security notice.
    assert!(
        preview.to_string().contains("desk:edit:confirm:10"),
        "{preview}"
    );
    let mut confirm_ev = event(11, "desk:edit:confirm:10", "20");
    confirm_ev["permissions"] = json!("1");
    let published = serde_json::to_value(
        router
            .route_owned(serde_json::from_value(confirm_ev).unwrap())
            .await
            .unwrap()
            .unwrap(),
    )
    .unwrap();
    assert!(published.get("private").is_none(), "{published}");
    assert_eq!(published["cards"][0]["color"], "#8a7cff", "{published}");
    assert_eq!(
        published["cards"][0]["footer"], "Staff replies within 24h.",
        "{published}"
    );
    assert_eq!(
        published["cards"][1]["footer"], "Never share passwords or access codes.",
        "{published}"
    );

    // Localized Italian keywords reset color ("nessuno") and footer ("predefinito").
    route(&router, event(13, "desk:edit:color", "20")).await;
    let mut reset_color = event(14, "desk:submit:13", "20");
    reset_color["kind"] = json!("form");
    reset_color["options"] = json!({"value": "nessuno"});
    route(&router, reset_color).await;
    route(&router, event(15, "desk:edit:footer", "20")).await;
    let mut reset_footer = event(16, "desk:submit:15", "20");
    reset_footer["kind"] = json!("form");
    reset_footer["options"] = json!({"footer": "predefinito"});
    route(&router, reset_footer).await;
    let preview = route(&router, event(17, "desk:edit:preview", "20")).await;
    assert!(preview["cards"][0].get("color").is_none(), "{preview}");
    assert!(preview["cards"][0].get("footer").is_none(), "{preview}");
    assert_eq!(
        preview["cards"][1]["footer"], "Never share passwords or access codes.",
        "{preview}"
    );
}
