use std::time::Duration;

use serde_json::{Value, json};
use torero::events::{GatewayEvent, parse_gateway_event};
use torero::ids::{MatadorId, ServerId};
use torero::{Client, Router};
use wiremock::matchers::{body_json, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::*;
use crate::app::language::Language;
use crate::config::{AppConfig, EnvironmentValues};

#[path = "room_tests.rs"]
mod rooms;
#[path = "support_tests.rs"]
mod support;

fn config(origin: Option<&str>) -> AppConfig {
    AppConfig::parse(EnvironmentValues {
        token: Some("fixture"),
        config_admins: Some("10:20,10:21,11:20"),
        welcome_picture: Some("welcome-art"),
        goodbye_picture: Some("goodbye-art"),
        setup_picture: Some("setup-art"),
        tea_picture: Some("tea-art"),
        home_picture: Some("home-art"),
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
    let kind = if matches!(
        name,
        "config" | "help" | "setup" | "clear" | "server" | "id"
    ) {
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
        assert!(!restricted.to_string().contains("/setup"));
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

#[tokio::test]
async fn every_language_switch_updates_setup_and_survives_a_new_router() {
    let (router, store) = panel().await;
    let mut start = route(&router, interaction(1, "setup")).await;
    for (i, lang) in Language::ALL
        .into_iter()
        .cycle()
        .skip(1)
        .take(8)
        .enumerate()
    {
        let id = 10 * (i as u32 + 1);
        let control = start["buttons"]
            .as_array()
            .unwrap()
            .iter()
            .find_map(|b| b["id"].as_str().filter(|v| v.starts_with("cfg:language:")))
            .unwrap();
        let menu = route(&router, interaction(id, control)).await;
        assert_eq!(
            menu["buttons"].as_array().unwrap().len(),
            Language::ALL.len() + 1
        );
        start = route(&router, click(id + 1, &menu, lang.name())).await;
        assert!(start.to_string().contains(lang.name()));
        assert!(start.to_string().contains("/setup"));
        let mut fresh = Router::new();
        Panel::register(
            &mut fresh,
            store.clone(),
            Arc::new(config(None).servers.unwrap()),
        )
        .unwrap();
        let after = route(&fresh, interaction(id + 2, "setup")).await;
        assert_eq!(after["cards"], start["cards"]);
        let mut other = interaction(id + 3, "setup");
        other["server_id"] = json!("11");
        let other = route(&fresh, other).await;
        assert_eq!(other["cards"][0]["title"], "Set up Quesadilla");
        if lang != Language::English {
            assert_ne!(after["cards"][0]["title"], other["cards"][0]["title"]);
        }
    }
}

#[tokio::test]
async fn language_is_admin_only_server_scoped_and_keeps_saved_greeting_text() {
    let store = Store::open("sqlite::memory:").await.unwrap();
    let server = ServerId::parse("10").unwrap();
    let mut greeting = Kind::Welcome.preset(&MatadorId::parse("30").unwrap());
    greeting
        .set_text("Our own title", "See the rules.")
        .unwrap();
    assert!(store.save(&server, &greeting).await.unwrap());
    let build = || {
        let settings = config(None);
        let mut router = crate::app::commands::configured(&settings, Default::default()).unwrap();
        Panel::register(
            &mut router,
            store.clone(),
            Arc::new(settings.servers.unwrap()),
        )
        .unwrap();
        router
    };
    let router = build();
    let start = route(&router, interaction(1, "setup")).await;
    let languages = route(&router, click(2, &start, "Language")).await;
    let mut forged = click(3, &languages, "Italiano");
    forged["person_id"] = json!("99");
    assert!(
        route(&router, forged)
            .await
            .to_string()
            .contains("Admin access needed")
    );
    assert_eq!(
        route(&router, interaction(4, "help")).await["cards"][0]["title"],
        "Meet Quesadilla"
    );
    let italian = route(&router, click(5, &languages, "Italiano")).await;
    assert_eq!(italian["cards"][0]["title"], "Configura Quesadilla");
    assert!(italian.to_string().contains("Moderazione"));
    assert!(italian.to_string().contains("Ticket"));
    assert!(!italian.to_string().contains("/clear"));
    assert!(
        route(&router, click(6, &languages, "English"))
            .await
            .get("buttons")
            .is_none()
    );
    drop(router);
    let router = build();
    let mut other = interaction(8, "help");
    other["server_id"] = json!("11");
    let (it, en) = tokio::join!(
        route(&router, interaction(7, "help")),
        route(&router, other)
    );
    assert_eq!(it["cards"][0]["title"], "Ciao, sono Quesadilla!");
    assert_eq!(en["cards"][0]["title"], "Meet Quesadilla");
    let saved = preview(&router, 9, "Benvenuto").await;
    assert_eq!(saved["cards"][0]["title"], "Our own title");
    let new = preview(&router, 11, "Arrivederci").await;
    assert_eq!(new["cards"][0]["title"], "A presto!");
    let home = route(&router, interaction(13, "config")).await;
    let menu = route(&router, click(14, &home, "Lingua")).await;
    let home = route(&router, click(15, &menu, "English")).await;
    assert_eq!(home["cards"][0]["title"], "Server settings");
    assert_eq!(
        store
            .read(&server, Kind::Welcome)
            .await
            .unwrap()
            .unwrap()
            .revision,
        1
    );
}

#[tokio::test]
async fn review_edit_keeps_icon_choice_and_removing_a_draft_does_not_enable_it() {
    let (router, store) = panel().await;
    let server = ServerId::parse("10").unwrap();
    let paused = Kind::Welcome.preset(&MatadorId::parse("30").unwrap());
    assert!(store.save(&server, &paused).await.unwrap());
    let start = route(&router, interaction(1, "setup")).await;
    let mut screen = route(&router, click(30, &start, "Auto messages")).await;
    assert!(screen.to_string().contains("Paused"));
    for (i, label) in [
        "Both",
        "Use this channel",
        "Next: Goodbye →",
        "Use this channel",
        "Continue →",
        "Maybe later",
        "Edit Welcome",
        "Review changes →",
        "Change selection",
        "Goodbye",
        "Use this channel",
        "Continue →",
    ]
    .iter()
    .enumerate()
    {
        screen = route(&router, click(2 + i as u32, &screen, label)).await;
    }
    assert_eq!(screen["cards"].as_array().unwrap().len(), 2);
    assert_eq!(screen["cards"][1]["title"], "See you around.");
    route(&router, click(20, &screen, "✓ Save greetings")).await;
    let welcome = store.read(&server, Kind::Welcome).await.unwrap().unwrap();
    assert!(!welcome.enabled);
    assert_eq!(welcome.revision, 1);
    assert!(
        store
            .read(&server, Kind::Goodbye)
            .await
            .unwrap()
            .unwrap()
            .enabled
    );
}

#[tokio::test]
async fn setup_keeps_drafts_private_until_review_and_separates_icon_consent() {
    let (router, store) = panel().await;
    let server = ServerId::parse("10").unwrap();
    let root = route(&router, interaction(1, "setup")).await;
    let start = route(&router, click(40, &root, "Auto messages")).await;
    assert_eq!(start["cards"][0]["picture"], "setup-art");
    let channels = route(&router, click(2, &start, "Welcome")).await;
    assert!(channels["menus"].is_array());
    let first = route(&router, click(41, &channels, "Use this channel")).await;
    let edit = route(&router, click(3, &first, "Edit text")).await;
    let mut submit = interaction(4, edit["form"]["id"].as_str().unwrap());
    submit["options"] = json!({"title":"Welcome aboard","body":"Coffee is ready."});
    let edited = route(&router, submit).await;
    let destination = route(&router, click(31, &edited, "← Channel")).await;
    let menu = route(&router, click(5, &destination, "← Back")).await;
    let channels = route(&router, click(6, &menu, "Welcome")).await;
    let welcome = route(&router, click(7, &channels, "Use this channel")).await;
    assert_eq!(welcome["cards"], edited["cards"]);
    let icons = route(&router, click(9, &welcome, "Continue →")).await;
    assert_eq!(icons["cards"][0]["picture"], "tea-art");
    assert_eq!(icons["cards"][0]["title"], "Make yourself at home.");
    assert_eq!(
        icons["cards"][0]["text"],
        "Add Quesadilla's icons and expressions to this server?"
    );
    assert_eq!(icons["cards"][1]["title"], "15 server emoji");
    let included = route(&router, click(10, &icons, "Include icons")).await;
    assert_eq!(included["cards"][1], edited["cards"][0]);
    let stale = click(11, &included, "Save & add icons");
    let again = route(&router, click(12, &included, "Change icons")).await;
    let review = route(&router, click(13, &again, "Maybe later")).await;
    assert!(store.read(&server, Kind::Welcome).await.unwrap().is_none());
    assert!(route(&router, stale).await.get("buttons").is_none());
    let save = click(14, &review, "✓ Save greetings");
    let done = route(&router, save.clone()).await;
    assert_eq!(done["cards"][0]["title"], "You're all set.");
    assert_eq!(done["cards"][0]["picture"], "home-art");
    assert!(done.to_string().contains("No icons added."));
    assert!(route(&router, save).await.get("buttons").is_none());
    assert!(
        store
            .icon_state(&server, "q_happy")
            .await
            .unwrap()
            .is_none()
    );
    let saved = store.read(&server, Kind::Welcome).await.unwrap().unwrap();
    assert_eq!(saved.title, "Welcome aboard");
    assert!(saved.enabled);
    assert!(store.read(&server, Kind::Goodbye).await.unwrap().is_none());
}

#[tokio::test]
async fn wizard_rejects_direct_save_and_cancels_without_mutation() {
    let (router, store) = panel().await;
    let server = ServerId::parse("10").unwrap();
    let start = route(&router, interaction(1, "setup")).await;
    let menu = route(&router, click(10, &start, "Auto messages")).await;
    let _draft = route(&router, click(2, &menu, "Goodbye")).await;
    let forged = route(&router, interaction(3, "cfg:save:2")).await;
    assert!(forged.to_string().contains("out of date"));
    let start = route(&router, interaction(4, SETUP)).await;
    let menu = route(&router, click(11, &start, "Auto messages")).await;
    let draft = route(&router, click(5, &menu, "Goodbye")).await;
    let plan = route(&router, click(51, &draft, "Use this channel")).await;
    let offer = route(&router, click(6, &plan, "Continue →")).await;
    let review = route(&router, click(7, &offer, "Include icons")).await;
    let cancelled = route(&router, click(8, &review, "Cancel")).await;
    assert!(cancelled.to_string().contains("Nothing changed"));
    assert!(store.read(&server, Kind::Goodbye).await.unwrap().is_none());
}

#[tokio::test]
async fn concurrent_goodbye_edit_rolls_back_both_wizard_writes() {
    let (router, store) = panel().await;
    let server = ServerId::parse("10").unwrap();
    let home = route(&router, interaction(1, "setup")).await;
    let menu = route(&router, click(20, &home, "Auto messages")).await;
    let destination = route(&router, click(2, &menu, "Both")).await;
    let first = route(&router, click(21, &destination, "Use this channel")).await;
    let next = route(&router, click(3, &first, "Next: Goodbye →")).await;
    let second = route(&router, click(31, &next, "Use this channel")).await;
    let offer = route(&router, click(4, &second, "Continue →")).await;
    let review = route(&router, click(5, &offer, "Include icons")).await;
    assert_eq!(review["cards"].as_array().unwrap().len(), 3);
    assert_eq!(review["cards"][1], first["cards"][0]);
    assert_eq!(review["cards"][2], second["cards"][0]);
    let external = Kind::Goodbye.preset(&MatadorId::parse("31").unwrap());
    assert!(store.save(&server, &external).await.unwrap());
    let stale = route(&router, click(6, &review, "Save & add icons")).await;
    assert!(stale.to_string().contains("out of date"));
    assert!(store.read(&server, Kind::Welcome).await.unwrap().is_none());
    let saved = store.read(&server, Kind::Goodbye).await.unwrap().unwrap();
    assert_eq!(saved.channel, external.channel);
    assert!(!saved.enabled);
}

#[tokio::test]
async fn icon_shortcut_returns_to_the_origin_and_cannot_bypass_review() {
    let (router, store) = panel().await;
    let settings = route(&router, interaction(1, "config")).await;
    let direct = route(&router, click(2, &settings, "Server icons")).await;
    let back = route(&router, click(3, &direct, "Back")).await;
    assert_eq!(back["cards"], settings["cards"]);
    let home = route(&router, interaction(4, "setup")).await;
    let menu = route(&router, click(50, &home, "Auto messages")).await;
    let first = route(&router, click(5, &menu, "Welcome")).await;
    let plan = route(&router, click(51, &first, "Use this channel")).await;
    let offer = route(&router, click(6, &plan, "Continue →")).await;
    assert!(!offer.to_string().contains("Install icons"));
    let invalid = route(&router, interaction(7, "cfg:install:6")).await;
    assert!(invalid.to_string().contains("out of date"));
    assert!(
        store
            .read(&ServerId::parse("10").unwrap(), Kind::Welcome)
            .await
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
async fn setup_consent_is_scoped_consumed_and_time_limited() {
    let (router, _) = panel().await;
    let home = route(&router, interaction(1, "setup")).await;
    let icons = route(&router, click(2, &home, "Icons")).await;
    let install = click(3, &icons, "Install icons");
    for (field, value) in [
        ("person_id", "21"),
        ("person_id", "99"),
        ("server_id", "11"),
        ("channel_id", "31"),
    ] {
        let mut event = install.clone();
        event[field] = json!(value);
        assert!(route(&router, event).await.get("buttons").is_none());
    }
    tokio::time::pause();
    tokio::time::advance(Duration::from_secs(301)).await;
    tokio::time::resume();
    assert!(
        route(&router, install)
            .await
            .to_string()
            .contains("out of date")
    );
}

async fn icon_claims(store: &Store, server: &ServerId) {
    let (a, b) = tokio::join!(
        store.claim_icon(server, "q_home"),
        store.claim_icon(server, "q_home")
    );
    assert_ne!(a.unwrap(), b.unwrap());
    assert!(!store.claim_icon(server, "q_home").await.unwrap());
    store
        .finish_icon(server, "q_home", false, Some("u-pack"))
        .await
        .unwrap();
    assert_eq!(
        store
            .retry_picture(server, "q_home")
            .await
            .unwrap()
            .as_deref(),
        Some("u-pack")
    );
    assert!(store.claim_icon(server, "q_home").await.unwrap());
    store
        .finish_icon(server, "q_home", true, None)
        .await
        .unwrap();
    assert_eq!(store.retry_picture(server, "q_home").await.unwrap(), None);
    assert!(!store.claim_icon(server, "q_home").await.unwrap());
    assert_eq!(
        store.icon_state(server, "q_home").await.unwrap().as_deref(),
        Some("added")
    );
}

#[tokio::test]
async fn icon_claims_are_atomic_and_server_local() {
    let store = Store::open("sqlite::memory:").await.unwrap();
    for id in ["10", "11"] {
        icon_claims(&store, &ServerId::parse(id).unwrap()).await;
    }
}

#[test]
fn missing_art_skips_the_duplicate_card_style() {
    let mut settings = config(None).servers.unwrap();
    settings.welcome = None;
    let mut draft = Kind::Welcome.preset(&MatadorId::parse("30").unwrap());
    assert_eq!(draft.style_label(&settings), "Card without image");
    draft.cycle_style(&settings);
    assert_eq!(draft.theme, Theme::Plain);
    draft.cycle_style(&settings);
    assert_eq!(draft.style_label(&settings), "Card without image");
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
    // Don't let simulated time elapse while SQLx waits on its SQLite worker.
    tokio::time::resume();
    let expired = route(&router, confirm).await;
    assert!(
        expired["cards"][0]["title"]
            .as_str()
            .unwrap()
            .contains("out of date")
    );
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
async fn first_steps_upgrade_preserves_previous_tenants_and_icon_claims() {
    sqlx::any::install_default_drivers();
    let pool = sqlx::any::AnyPoolOptions::new()
        .max_connections(1)
        .connect("sqlite::memory:")
        .await
        .unwrap();
    let migrations = sqlx::migrate!("./migrations");
    migrations.run_to(12, &pool).await.unwrap();
    sqlx::query("INSERT INTO server_language VALUES ('10','uk')")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO server_icons VALUES ('10','q_home','added'),('11','q_home','pending')",
    )
    .execute(&pool)
    .await
    .unwrap();
    migrations.run(&pool).await.unwrap();
    let stages = sqlx::query_as::<_, (String, String)>(
        "SELECT server_id,stage FROM setup_checklists ORDER BY server_id",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(
        stages,
        vec![("10".into(), "done".into()), ("11".into(), "done".into())]
    );
    let rows=sqlx::query_as::<_,(String,String,Option<String>,Option<String>)>(
        "SELECT server_id,state,language,retry_picture FROM server_icons LEFT JOIN server_language USING(server_id) ORDER BY server_id")
        .fetch_all(&pool).await.unwrap();
    assert_eq!(
        rows,
        vec![
            ("10".into(), "added".into(), Some("uk".into()), None),
            ("11".into(), "pending".into(), None, None)
        ]
    );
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
    icon_claims(&store, &server).await;
    let reopened = Store::open(&url).await.unwrap();
    support::ticket_lifecycle(&store, &reopened).await;
    assert!(
        store
            .set_language(&server, Language::English, Language::Italian)
            .await
            .unwrap()
    );
    assert!(
        !reopened
            .set_language(&server, Language::English, Language::English)
            .await
            .unwrap()
    );
    assert!(
        reopened
            .set_language(&server, Language::Italian, Language::English)
            .await
            .unwrap()
    );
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
async fn names_fall_back_to_ids_and_cannot_trigger_mentions_or_expand_more_tokens() {
    let settings = config(None).servers.unwrap();
    let server = ServerId::parse("10").unwrap();
    let user = MatadorId::parse("42").unwrap();
    let mut greeting = Kind::Welcome.preset(&MatadorId::parse("30").unwrap());
    greeting
        .set_text("Hi {username}", "{server_name} / {server_id} / {user_id}")
        .unwrap();
    let render = |username| {
        serde_json::to_value(
            greeting
                .render_member(&settings, &server, &user, username)
                .unwrap()
                .payload(),
        )
        .unwrap()
    };
    let fallback = render(None);
    assert_eq!(fallback["cards"][0]["title"], "Hi 42");
    assert_eq!(fallback["cards"][0]["text"], "10 / 10 / 42");
    let actual = render(Some("@all{user_id}\n"));
    let title = actual["cards"][0]["title"].as_str().unwrap();
    assert!(!title.contains(['@', '\n', '{', '}']) && !title.contains("42"));
    assert!(greeting.set_text("Hi {user}", "Hello").is_err());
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
