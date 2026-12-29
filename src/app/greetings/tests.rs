use std::time::Duration;

use serde_json::{Value, json};
use torero::events::{GatewayEvent, parse_gateway_event};
use torero::ids::{MatadorId, ServerId};
use torero::{Client, Router};
use wiremock::matchers::{body_json, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::*;
use crate::config::{AppConfig, EnvironmentValues};

fn config(origin: Option<&str>) -> AppConfig {
    AppConfig::parse(EnvironmentValues {
        token: Some("fixture"),
        config_admins: Some("10:20,10:21,11:20"),
        welcome_picture: Some("welcome-art"),
        goodbye_picture: Some("goodbye-art"),
        base_url: origin,
        ..Default::default()
    })
    .unwrap()
}

async fn panel() -> (Router, Store) {
    let store = Store::open("sqlite::memory:").await.unwrap();
    let mut router = Router::new();
    Panel::register(
        &mut router,
        store.clone(),
        Arc::new(config(None).servers.unwrap()),
    )
    .unwrap();
    (router, store)
}

fn interaction(id: u32, name: &str) -> Value {
    let kind = if matches!(name, "config" | "help") {
        "command"
    } else if name.starts_with("cfg:submit:") || name.starts_with("cfg:picture:") {
        "form"
    } else {
        "button"
    };
    json!({"id":id.to_string(), "token":"fixture", "kind":kind, "name":name,
        "server_id":"10", "channel_id":"30", "person_id":"20"})
}

async fn route(router: &Router, event: Value) -> Value {
    let reply = router
        .route_owned(serde_json::from_value(event).unwrap())
        .await
        .unwrap()
        .unwrap();
    reply.validate().unwrap();
    let response = serde_json::to_value(reply).unwrap();
    assert!(response["private"] == true || response.get("form").is_some());
    response
}

fn click(id: u32, panel: &Value, label: &str) -> Value {
    let button = panel["buttons"]
        .as_array()
        .unwrap()
        .iter()
        .find(|b| b["label"] == label)
        .unwrap();
    interaction(id, button["id"].as_str().unwrap())
}

async fn preview(router: &Router, start: u32, label: &str) -> Value {
    let home = route(router, interaction(start, "config")).await;
    route(router, click(start + 1, &home, label)).await
}

#[tokio::test]
async fn settings_shortcut_opens_the_real_panel_and_rechecks_current_authority() {
    let config = config(None);
    let mut router = crate::app::commands::configured(&config, Default::default()).unwrap();
    let store = Store::open("sqlite::memory:").await.unwrap();
    Panel::register(&mut router, store, Arc::new(config.servers.unwrap())).unwrap();
    let home = route(&router, interaction(1, "help")).await;
    let open = click(2, &home, "Server settings");
    for (key, value) in [
        ("person_id", json!("40")),
        ("server_id", json!("90")),
        ("user_id", json!("31")),
        ("channel_id", Value::Null),
    ] {
        let mut other = interaction(3, "help");
        other[key] = value.clone();
        let restricted = route(&router, other).await;
        assert!(!restricted.to_string().contains("/config"));
        assert!(!restricted.to_string().contains(OPEN));
        let mut stale = open.clone();
        stale[key] = value;
        let denied = route(&router, stale).await;
        assert!(denied.get("buttons").is_none() && denied.get("update").is_none());
    }
    let panel = route(&router, open).await;
    assert_eq!(panel["update"], true);
    let preview = route(&router, click(4, &panel, "Welcome")).await;
    assert_eq!(preview["cards"][0]["picture"], "welcome-art");
    assert!(preview["cards"][0].get("color").is_none());
}

#[test]
fn missing_art_skips_the_duplicate_card_style() {
    let mut settings = config(None).servers.unwrap();
    settings.welcome = None;
    let mut draft = Kind::Welcome.preset(&MatadorId::parse("30").unwrap());
    assert_eq!(draft.style_label(&settings), "Card");
    draft.cycle_style(&settings);
    assert_eq!(draft.theme, Theme::Plain);
    draft.cycle_style(&settings);
    assert_eq!(draft.style_label(&settings), "Card");
}

#[tokio::test]
async fn pictures_are_scoped_to_one_greeting_and_only_saved_on_confirmation() {
    let (router, store) = panel().await;
    let mut draft = preview(&router, 1, "Welcome").await;
    let server = ServerId::parse("10").unwrap();
    for (i, input) in [
        "https://example.org/private",
        "../secret",
        "https://matador.chat/api/v1/media/a/b",
        "u-workshop",
    ]
    .iter()
    .enumerate()
    {
        let id = 3 + i as u32 * 2;
        let form = route(&router, click(id, &draft, "Image")).await;
        let mut submit = interaction(id + 1, form["form"]["id"].as_str().unwrap());
        submit["options"] = json!({"picture":input});
        draft = route(&router, submit).await;
        if *input != "u-workshop" {
            assert!(!draft.to_string().contains(input));
            assert_eq!(draft["cards"][0]["picture"], "welcome-art");
            assert!(!draft.to_string().contains("Enable here"));
        }
    }
    assert_eq!(draft["cards"][0]["picture"], "u-workshop");
    assert!(store.read(&server, Kind::Welcome).await.unwrap().is_none());
    route(&router, click(11, &draft, "Enable here")).await;
    assert_eq!(
        preview(&router, 12, "Goodbye").await["cards"][0]["picture"],
        "goodbye-art"
    );
    let mut draft = preview(&router, 14, "Welcome").await;
    assert_eq!(draft["cards"][0]["picture"], "u-workshop");
    for (id, input, expected) in [
        (16, "none", Value::Null),
        (18, "default", json!("welcome-art")),
    ] {
        let form = route(&router, click(id, &draft, "Image")).await;
        let mut submit = interaction(id + 1, form["form"]["id"].as_str().unwrap());
        submit["options"] = json!({"picture":input});
        draft = route(&router, submit).await;
        assert_eq!(draft["cards"][0]["picture"], expected);
    }
    route(&router, click(20, &draft, "Save changes")).await;
    assert!(
        store
            .read(&server, Kind::Welcome)
            .await
            .unwrap()
            .unwrap()
            .custom_picture
            .is_none()
    );
}

#[tokio::test]
async fn config_rechecks_identity_scope_expiry_and_one_time_buttons() {
    let (router, store) = panel().await;
    let preview = preview(&router, 1, "Welcome").await;
    let confirm = click(3, &preview, "Enable here");
    for (field, value) in [
        ("server_id", json!("11")),
        ("channel_id", json!("31")),
        ("person_id", json!("21")),
        ("person_id", json!("99")),
        ("server_id", Value::Null),
        ("user_id", json!("22")),
        ("channel", json!({"id":"41"})),
    ] {
        let mut bad = confirm.clone();
        bad[field] = value;
        let denied = route(&router, bad).await;
        assert!(denied.get("update").is_none() && denied.get("buttons").is_none());
        assert!(denied["cards"][0].get("picture").is_none());
    }
    let server = ServerId::parse("10").unwrap();
    assert!(store.read(&server, Kind::Welcome).await.unwrap().is_none());
    tokio::time::pause();
    tokio::time::advance(Duration::from_secs(301)).await;
    let expired = route(&router, confirm).await;
    assert!(
        expired["cards"][0]["title"]
            .as_str()
            .unwrap()
            .contains("out of date")
    );
    tokio::time::resume();
    assert!(store.read(&server, Kind::Welcome).await.unwrap().is_none());
}

#[tokio::test]
async fn edit_preview_save_pause_and_resume_preserve_the_right_text() {
    let (router, store) = panel().await;
    let draft = preview(&router, 1, "Welcome").await;
    let edit = route(&router, click(3, &draft, "Edit text")).await;
    let mut submission = interaction(4, edit["form"]["id"].as_str().unwrap());
    submission["options"] =
        json!({"title":"Hello {user_id}", "body":"Read the rules in server {server_id}."});
    let edited = route(&router, submission).await;
    assert_eq!(edited["cards"][0]["title"], "Hello 20");
    assert_eq!(edited["cards"][0]["picture"], "welcome-art");
    let server = ServerId::parse("10").unwrap();
    assert!(store.read(&server, Kind::Welcome).await.unwrap().is_none());
    let save = click(5, &edited, "Enable here");
    let (a, b) = tokio::join!(route(&router, save.clone()), route(&router, save));
    assert_ne!(a["update"] == true, b["update"] == true);
    let saved = store.read(&server, Kind::Welcome).await.unwrap().unwrap();
    assert!(saved.enabled);
    assert_eq!(saved.revision, 1);
    assert_eq!(saved.title, "Hello {user_id}");
    assert!(store.read(&server, Kind::Goodbye).await.unwrap().is_none());
    let again = preview(&router, 6, "Welcome").await;
    let mono = route(&router, click(8, &again, "Next style")).await;
    assert!(mono["cards"][0].get("picture").is_none());
    let plain = route(&router, click(9, &mono, "Next style")).await;
    assert!(plain.get("cards").is_none());
    let pause = route(&router, click(10, &plain, "Pause")).await;
    route(&router, click(11, &pause, "Confirm pause")).await;
    let saved = store.read(&server, Kind::Welcome).await.unwrap().unwrap();
    assert!(!saved.enabled);
    assert_eq!(saved.theme, Theme::Signature);
    let resume = preview(&router, 12, "Welcome").await;
    assert_eq!(resume["cards"], edited["cards"]);
    route(&router, click(14, &resume, "Enable here")).await;
    assert!(
        store
            .read(&server, Kind::Welcome)
            .await
            .unwrap()
            .unwrap()
            .enabled
    );
}

#[tokio::test]
async fn dismissing_an_editor_preserves_the_preview_but_invalidates_late_submissions() {
    let (router, _) = panel().await;
    let preview = preview(&router, 1, "Welcome").await;
    let form = route(&router, click(3, &preview, "Edit text")).await;
    let next = route(&router, click(4, &preview, "Next style")).await;
    assert!(next["cards"][0].get("picture").is_none());
    let old = route(
        &router,
        interaction(5, form["form"]["id"].as_str().unwrap()),
    )
    .await;
    assert!(old.get("buttons").is_none());
    assert!(
        old["cards"][0]["title"]
            .as_str()
            .unwrap()
            .contains("out of date")
    );
    assert_eq!(
        route(&router, click(6, &next, "Enable here")).await["update"],
        true
    );
}

#[tokio::test]
async fn malformed_templates_cannot_be_published() {
    let (router, store) = panel().await;
    let mut draft = preview(&router, 1, "Goodbye").await;
    for (i, body) in [
        "@all",
        "<@123>",
        "{unknown}",
        "}",
        "   ",
        "a\u{0}b",
        &"a".repeat(801),
    ]
    .iter()
    .enumerate()
    {
        let id = i as u32 * 2 + 3;
        let edit = route(&router, click(id, &draft, "Edit text")).await;
        let mut submit = interaction(id + 1, edit["form"]["id"].as_str().unwrap());
        submit["options"] = json!({"title":"Changed","body":body});
        let rejected = route(&router, submit).await;
        assert_eq!(rejected["cards"], draft["cards"]);
        assert!(
            !rejected["buttons"]
                .as_array()
                .unwrap()
                .iter()
                .any(|b| b["label"] == "Enable here")
        );
        assert!(
            rejected["content"]
                .as_str()
                .unwrap()
                .contains("previous draft")
        );
        draft = rejected;
    }
    assert!(
        store
            .read(&ServerId::parse("10").unwrap(), Kind::Goodbye)
            .await
            .unwrap()
            .is_none()
    );
}

async fn concurrent_writes(store: &Store, server: &ServerId) {
    let mut first = Kind::Welcome.preset(&MatadorId::parse("22").unwrap());
    first.enabled = true;
    first.set_picture("u-lobby").unwrap();
    let mut second = first.clone();
    second.title = "Second admin".into();
    for version in 0..2 {
        first.revision = version;
        second.revision = version;
        let (a, b) = tokio::join!(store.save(server, &first), store.save(server, &second));
        assert_ne!(a.unwrap(), b.unwrap());
        let saved = store.read(server, Kind::Welcome).await.unwrap().unwrap();
        assert_eq!(saved.revision, version + 1);
        assert_eq!(saved.custom_picture.as_deref(), Some("u-lobby"));
    }
}

#[tokio::test]
async fn sqlite_rejects_competing_inserts_and_edits() {
    let store = Store::open("sqlite::memory:").await.unwrap();
    concurrent_writes(&store, &ServerId::parse("10").unwrap()).await;
}

#[tokio::test]
#[ignore = "requires a dedicated temporary PostgreSQL test database"]
async fn postgres_migrates_and_rejects_stale_edits() {
    let url = std::env::var("QUESADILLA_TEST_POSTGRES").expect("set a test database");
    assert!(url.starts_with("postgres://") || url.starts_with("postgresql://"));
    let store = Store::open(&url).await.unwrap();
    let server = ServerId::parse(&std::process::id().to_string()).unwrap();
    concurrent_writes(&store, &server).await;
    let reopened = Store::open(&url).await.unwrap();
    assert_eq!(
        reopened
            .read(&server, Kind::Welcome)
            .await
            .unwrap()
            .unwrap()
            .revision,
        2
    );
}

fn member(kind: &str, server: &str, user: &str) -> GatewayEvent {
    parse_gateway_event(&json!({"t":kind,"d":{"server_id":server,"user_id":user}}).to_string())
        .unwrap()
}

#[tokio::test]
async fn delivery_is_ordered_scoped_and_does_not_retry_failed_posts() {
    let http = MockServer::start().await;
    let app = config(Some(&http.uri()));
    let settings = Arc::new(app.servers.unwrap());
    let store = Store::open("sqlite::memory:").await.unwrap();
    let server = ServerId::parse("10").unwrap();
    for (kind, channel, expected, status) in
        [(Kind::Welcome, "30", 2, 429), (Kind::Goodbye, "31", 1, 204)]
    {
        let mut greeting = kind.preset(&MatadorId::parse(channel).unwrap());
        greeting.set_text("Event", "User {user_id}").unwrap();
        greeting.enabled = true;
        assert!(store.save(&server, &greeting).await.unwrap());
        let payload = greeting
            .render(&settings, &server, &MatadorId::parse("42").unwrap())
            .unwrap()
            .payload();
        Mock::given(method("POST"))
            .and(path(format!("/api/v1/channels/{channel}/messages")))
            .and(body_json(payload))
            .respond_with(ResponseTemplate::new(status))
            .expect(expected)
            .mount(&http)
            .await;
    }
    let mut workers =
        Delivery::new(store, settings).start(Client::with_origin(app.base_url, app.token).unwrap());
    workers.set_bot(Some(MatadorId::parse("77").unwrap()));
    workers.submit(member("MEMBER_JOIN", "10", "77"));
    workers.submit(member("MEMBER_JOIN", "11", "42"));
    workers.submit(member("MEMBER_JOIN", "12", "42"));
    for kind in [
        "MEMBER_UPDATE",
        "MEMBER_JOIN",
        "MEMBER_JOIN",
        "MEMBER_LEAVE",
        "MEMBER_LEAVE",
        "MEMBER_JOIN",
    ] {
        workers.submit(member(kind, "10", "42"));
    }
    workers.finish().await;
    let requests = http.received_requests().await.unwrap();
    assert_eq!(requests.len(), 3);
    assert!(requests[1].url.path().contains("/31/"));
}
