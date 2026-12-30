use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use serde_json::json;
use sqlx::any::AnyPoolOptions;
use tokio::net::TcpListener;
use tokio::time::timeout;
use tokio_tungstenite::{accept_async, tungstenite::Message as WsMessage};
use torero::events::CacheStatus;
use torero::ids::{MatadorId, ServerId};
use torero::{BotToken, Client, Gateway};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::Roles;
use super::panels::{
    PanelItem, PanelMode, PanelState, PanelStore, RolePanel, RoleRisk, payload, selection_writes,
};
use crate::app::session::Pending;
use crate::config::{AppConfig, EnvironmentValues};

async fn pool() -> sqlx::AnyPool {
    sqlx::any::install_default_drivers();
    let pool = AnyPoolOptions::new()
        .max_connections(1)
        .connect("sqlite::memory:")
        .await
        .unwrap();
    sqlx::migrate!("./migrations").run(&pool).await.unwrap();
    pool
}

fn ready() -> String {
    r#"{"t":"READY","d":{"me":{"id":"77"},"servers":[{"id":"10","owner_id":"20","name":"Fixture",
"channels":[
{"id":"30","server_id":"10","name":"roles","kind":"text","overwrites":[{"target":"61","member":false,"allow":"1024","deny":"0"}]},
{"id":"31","server_id":"10","name":"other","kind":"text","overwrites":[]}
],
"roles":[
{"id":"10","server_id":"10","name":"everyone","permissions":"0","position":0},
{"id":"60","server_id":"10","name":"Books","permissions":"0","position":1},
{"id":"61","server_id":"10","name":"Admin","permissions":"1","position":2},
{"id":"62","server_id":"10","name":"Bot","permissions":"12","position":5}
],
"members":[
{"user":{"id":"20"},"server_id":"10","roles":[]},
{"user":{"id":"42","bot":false},"server_id":"10","roles":[]},
{"user":{"id":"43","bot":false},"server_id":"10","roles":["60"]},
{"user":{"id":"77","bot":true},"server_id":"10","roles":["62"]}
]
}]}}"#
        .into()
}

async fn feed(directory: torero::ServerCache) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let gateway = Gateway::with_origin(url.parse().unwrap(), BotToken::parse("fixture").unwrap())
        .unwrap()
        .with_server_cache(directory.clone())
        .with_server_snapshots();
    tokio::spawn(async move {
        let _ = gateway.listen(|_| async {}).await;
    });
    tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let mut socket = accept_async(stream).await.unwrap();
        use futures_util::SinkExt;
        socket.send(WsMessage::text(ready())).await.unwrap();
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

async fn fixture(api: &MockServer) -> (Roles, sqlx::AnyPool) {
    let app = AppConfig::parse(EnvironmentValues {
        token: Some("fixture"),
        config_admins: Some("10:20"),
        base_url: Some(&api.uri()),
        ..Default::default()
    })
    .unwrap();
    let settings = Arc::new(app.servers.unwrap());
    feed(settings.admins.directory.clone()).await;
    let pool = pool().await;
    (
        Roles {
            pool: pool.clone(),
            settings,
            client: Client::with_origin(app.base_url, app.token).unwrap(),
            pending: Pending::new(),
            panel_pending: Pending::new(),
        },
        pool,
    )
}

fn interaction(id: u32, name: &str, person: &str) -> serde_json::Value {
    let kind = if name.starts_with("roles:panel:form:")
        || name.starts_with("roles:panel:labels:")
        || name.starts_with("roles:panel:color:")
        || name.starts_with("roles:panel:picture:")
    {
        "form"
    } else if name.contains(":pub:") && name.matches(':').count() == 3
        || name.contains(":roles:")
        || name.contains(":remove-menu:")
        || name.contains(":channel-menu:")
        || name == "roles:panel:open-menu"
    {
        "menu"
    } else {
        "button"
    };
    json!({"id":id.to_string(),"token":"fixture","kind":kind,"name":name,
        "server_id":"10","channel_id":"30","person_id":person,
        "permissions":if person == "20" {"1"} else {"0"}})
}

async fn route(router: &torero::Router, event: serde_json::Value) -> serde_json::Value {
    let reply = router
        .route_owned(serde_json::from_value(event).unwrap())
        .await
        .unwrap()
        .unwrap();
    reply.validate().unwrap();
    serde_json::to_value(reply).unwrap()
}

fn risk(base: u64) -> RoleRisk {
    RoleRisk {
        base,
        overwrites: Vec::new(),
    }
}

fn item(role: &str, label: &str, position: i64) -> PanelItem {
    PanelItem {
        role: MatadorId::parse(role).unwrap(),
        label: label.into(),
        risk: risk(0),
        position,
    }
}

fn make_panel(mode: PanelMode) -> RolePanel {
    RolePanel {
        server: ServerId::parse("10").unwrap(),
        id: "panel-1".into(),
        channel: MatadorId::parse("30").unwrap(),
        message: Some(MatadorId::parse("900").unwrap()),
        owner: MatadorId::parse("20").unwrap(),
        mode,
        title: "Choose roles".into(),
        body: "Pick what fits you.".into(),
        picture: None,
        color: Some("#8a7cff".into()),
        state: PanelState::Active,
        revision: 1,
    }
}

#[test]
fn panel_payloads_encode_mode_revision_and_labels() {
    let items = vec![item("60", "Books", 0), item("61", "Admin", 1)];
    let toggle =
        serde_json::to_value(payload(&make_panel(PanelMode::Toggle), &items).unwrap()).unwrap();
    assert_eq!(toggle["buttons"][0]["id"], "roles:pub:panel-1:1:60");
    assert_eq!(toggle["buttons"][0]["label"], "Books");
    assert_eq!(toggle["buttons"][1]["id"], "roles:pub:panel-1:1:61");

    let menu =
        serde_json::to_value(payload(&make_panel(PanelMode::Exclusive), &items).unwrap()).unwrap();
    assert_eq!(menu["menus"][0]["id"], "roles:pub:panel-1:1");
    assert_eq!(menu["menus"][0]["choices"][1]["label"], "Admin");
}

#[test]
fn selection_semantics_match_toggle_multi_select_and_exclusive_modes() {
    let items = vec![item("60", "Books", 0), item("61", "Admin", 1)];
    let held = HashSet::from([MatadorId::parse("60").unwrap()]);

    let toggle = selection_writes(
        PanelMode::Toggle,
        &items,
        &held,
        &[],
        Some(&MatadorId::parse("61").unwrap()),
    )
    .unwrap();
    assert_eq!(toggle.len(), 1);
    assert!(toggle[0].1);

    let selected = vec!["61".to_owned()];
    let select = selection_writes(PanelMode::Select, &items, &held, &selected, None).unwrap();
    assert_eq!(select.len(), 2);
    assert!(
        select
            .iter()
            .any(|(item, add)| item.role.as_str() == "60" && !*add)
    );
    assert!(
        select
            .iter()
            .any(|(item, add)| item.role.as_str() == "61" && *add)
    );

    let exclusive = selection_writes(PanelMode::Exclusive, &items, &held, &selected, None).unwrap();
    assert_eq!(exclusive.len(), 2);
    let same = selection_writes(
        PanelMode::Exclusive,
        &items,
        &HashSet::from([MatadorId::parse("61").unwrap()]),
        &selected,
        None,
    )
    .unwrap();
    assert!(same.is_empty());
}

#[tokio::test]
async fn panel_rows_round_trip_with_exact_risk_evidence() {
    let pool = pool().await;
    let now = crate::app::session::now();
    let store = PanelStore(pool.clone());
    let panel = make_panel(PanelMode::Toggle);
    let mut admin = item("61", "Admin", 1);
    admin.risk = RoleRisk {
        base: 1,
        overwrites: vec![super::panels::RiskRule {
            channel: "30".into(),
            allow: 1024,
            deny: 0,
        }],
    };
    let items = vec![item("60", "Books", 0), admin];
    assert!(store.create(&panel, &items, now).await.unwrap());
    let (loaded, loaded_items) = store.get(&panel.server, &panel.id).await.unwrap().unwrap();
    assert_eq!(loaded.state, PanelState::Paused);
    assert_eq!(loaded_items, items);
    assert!(
        store
            .attach_message(&loaded, &MatadorId::parse("901").unwrap(), now)
            .await
            .unwrap()
    );
    let (active, _) = store.get(&panel.server, &panel.id).await.unwrap().unwrap();
    assert_eq!(active.state, PanelState::Active);
    assert_eq!(active.message.as_ref().unwrap().as_str(), "901");

    let other_server = ServerId::parse("11").unwrap();
    assert!(store.get(&other_server, &panel.id).await.unwrap().is_none());
    let mut second = make_panel(PanelMode::Select);
    second.id = "panel-2".into();
    assert!(store.create(&second, &items, now).await.unwrap());
    assert_eq!(store.list(&panel.server).await.unwrap().len(), 2);
}

#[tokio::test]
async fn public_toggle_applies_once_and_stale_revisions_do_not_write() {
    let api = MockServer::start().await;
    Mock::given(method("PUT"))
        .and(path("/api/v1/servers/10/members/42/roles/60"))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&api)
        .await;
    let (roles, pool) = fixture(&api).await;
    let server = roles
        .settings
        .admins
        .directory
        .server(&ServerId::parse("10").unwrap())
        .unwrap();
    let role = MatadorId::parse("60").unwrap();
    let risk = RoleRisk::inspect(&server, &role).unwrap();
    let panel = make_panel(PanelMode::Toggle);
    let items = vec![PanelItem {
        role,
        label: "Books".into(),
        risk,
        position: 0,
    }];
    assert!(
        PanelStore(pool.clone())
            .create(&panel, &items, crate::app::session::now())
            .await
            .unwrap()
    );
    assert!(
        PanelStore(pool.clone())
            .attach_message(
                &panel,
                &MatadorId::parse("900").unwrap(),
                crate::app::session::now()
            )
            .await
            .unwrap()
    );

    let restarted = Roles {
        pool: pool.clone(),
        settings: roles.settings.clone(),
        client: roles.client.clone(),
        pending: Pending::new(),
        panel_pending: Pending::new(),
    };
    let mut router = torero::Router::new();
    super::register(
        &mut router,
        restarted.settings.clone(),
        pool.clone(),
        restarted.client.clone(),
    )
    .unwrap();
    let reply = route(&router, interaction(1, "roles:pub:panel-1:1:60", "42")).await;
    assert!(reply.to_string().contains("Role update"), "{reply}");
    assert!(reply.to_string().contains("Confirmed"), "{reply}");

    let stale = route(&router, interaction(2, "roles:pub:panel-1:2:60", "42")).await;
    assert!(stale.to_string().contains("Panel unavailable"), "{stale}");
    let put_count = api
        .received_requests()
        .await
        .unwrap()
        .iter()
        .filter(|request| {
            request.method == "PUT"
                && request.url.path() == "/api/v1/servers/10/members/42/roles/60"
        })
        .count();
    assert_eq!(put_count, 1);
    let outcome = sqlx::query_scalar::<_, String>(
        "SELECT outcome FROM role_events WHERE server_id='10' AND label='Books'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(outcome, "ok");
}

#[tokio::test]
async fn permission_drift_blocks_public_clicks_before_any_write() {
    let api = MockServer::start().await;
    let (roles, pool) = fixture(&api).await;
    let panel = make_panel(PanelMode::Toggle);
    let mut items = vec![item("60", "Books", 0)];
    items[0].risk = risk(1);
    assert!(
        PanelStore(pool.clone())
            .create(&panel, &items, crate::app::session::now())
            .await
            .unwrap()
    );
    assert!(
        PanelStore(pool.clone())
            .attach_message(
                &panel,
                &MatadorId::parse("900").unwrap(),
                crate::app::session::now()
            )
            .await
            .unwrap()
    );
    let restarted = Roles {
        pool: pool.clone(),
        settings: roles.settings.clone(),
        client: roles.client.clone(),
        pending: Pending::new(),
        panel_pending: Pending::new(),
    };
    let mut router = torero::Router::new();
    super::register(
        &mut router,
        restarted.settings.clone(),
        pool.clone(),
        restarted.client.clone(),
    )
    .unwrap();
    let reply = route(&router, interaction(1, "roles:pub:panel-1:1:60", "42")).await;
    assert!(reply.to_string().contains("Panel needs review"), "{reply}");
    assert!(
        api.received_requests()
            .await
            .unwrap()
            .iter()
            .all(|request| { request.url.path() != "/api/v1/servers/10/members/42/roles/60" })
    );
}

#[tokio::test]
async fn owner_wizard_requires_two_confirmations_for_critical_roles() {
    let api = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/v1/channels/30/messages"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({"id":"900","channel_id":"30"})),
        )
        .expect(1)
        .mount(&api)
        .await;
    let (roles, pool) = fixture(&api).await;
    let mut router = torero::Router::new();
    super::register(
        &mut router,
        roles.settings.clone(),
        pool.clone(),
        roles.client.clone(),
    )
    .unwrap();

    let home = route(&router, interaction(1, "roles:panel", "20")).await;
    assert!(home.to_string().contains("Public role panels"), "{home}");
    let modes = route(&router, interaction(2, "roles:panel:new", "20")).await;
    assert!(
        modes.to_string().contains("Choose the panel mode"),
        "{modes}"
    );
    let picker = route(&router, interaction(3, "roles:panel:mode:2:toggle", "20")).await;
    let role_menu = picker["menus"][0]["id"].as_str().unwrap().to_owned();
    assert_eq!(role_menu, "roles:panel:roles:3", "{picker}");

    let mut choose = interaction(4, &role_menu, "20");
    choose["values"] = json!(["61"]);
    let review = route(&router, choose).await;
    assert!(review.to_string().contains("Admin"), "{review}");
    let form = route(&router, interaction(5, "roles:panel:content:4", "20")).await;
    assert!(form.get("form").is_some(), "{form}");
    let fields = form["form"]["fields"].as_array().unwrap();
    assert_eq!(fields.len(), 2, "{form}");
    assert!(!form.to_string().contains("optional"), "{form}");

    let mut submit = interaction(6, "roles:panel:form:5", "20");
    submit["options"] = json!({
        "title":"Server permissions",
        "body":"Choose only what you need."
    });
    let risks = route(&router, submit).await;
    assert!(risks.to_string().contains("Review role risks"), "{risks}");
    assert!(risks.to_string().contains("Administrator"), "{risks}");
    assert!(risks.to_string().contains("roles:panel:ack1:6"), "{risks}");
    assert!(
        risks.to_string().contains("roles:panel:picture-form:6"),
        "{risks}"
    );
    assert!(!risks.to_string().contains("channel-menu"), "{risks}");

    let final_warning = route(&router, interaction(7, "roles:panel:ack1:6", "20")).await;
    assert!(
        final_warning
            .to_string()
            .contains("Final dangerous-role confirmation"),
        "{final_warning}"
    );
    assert!(
        final_warning.to_string().contains("roles:panel:ack2:7"),
        "{final_warning}"
    );
    let channels = route(&router, interaction(8, "roles:panel:ack2:7", "20")).await;
    assert!(
        channels.to_string().contains("roles:panel:labels-form:8"),
        "{channels}"
    );
    let labels_button = channels["buttons"]
        .as_array()
        .unwrap()
        .iter()
        .find(|button| button["label"] == "Custom labels")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let labels_form = route(&router, interaction(9, &labels_button, "20")).await;
    assert_eq!(
        labels_form["form"]["id"], "roles:panel:labels:9",
        "{labels_form}"
    );
    let mut labels = interaction(10, "roles:panel:labels:9", "20");
    labels["options"] = json!({"value":"Moderation"});
    let channels = route(&router, labels).await;
    assert!(
        channels.to_string().contains("roles:panel:picture-form:10"),
        "{channels}"
    );
    let picture_button = channels["buttons"]
        .as_array()
        .unwrap()
        .iter()
        .find(|button| button["label"] == "Image")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let picture_form = route(&router, interaction(11, &picture_button, "20")).await;
    assert_eq!(
        picture_form["form"]["id"], "roles:panel:picture:11",
        "{picture_form}"
    );
    let mut picture = interaction(12, "roles:panel:picture:11", "20");
    picture["options"] =
        json!({"picture":"https://matador.chat/api/v1/media/panel.gif?download=1"});
    let channels = route(&router, picture).await;
    assert_eq!(channels["cards"][0]["picture"], "u-panel", "{channels}");
    let color_button = channels["buttons"]
        .as_array()
        .unwrap()
        .iter()
        .find(|button| button["label"] == "Card color")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(color_button, "roles:panel:color-form:12");
    let color_form = route(&router, interaction(13, &color_button, "20")).await;
    assert_eq!(
        color_form["form"]["id"], "roles:panel:color:13",
        "{color_form}"
    );
    let mut empty_color = interaction(14, "roles:panel:color:13", "20");
    empty_color["options"] = json!({"value":""});
    let channels = route(&router, empty_color).await;
    let channel_menu = channels["menus"][0]["id"].as_str().unwrap().to_owned();
    assert_eq!(channel_menu, "roles:panel:channel-menu:14", "{channels}");

    let mut choose_channel = interaction(15, &channel_menu, "20");
    choose_channel["values"] = json!(["30"]);
    let confirmation = route(&router, choose_channel).await;
    assert!(
        confirmation.to_string().contains("roles:panel:publish:15"),
        "{confirmation}"
    );
    let done = route(&router, interaction(16, "roles:panel:publish:15", "20")).await;
    assert!(
        done.to_string().contains("public role panel is active"),
        "{done}"
    );

    let store = PanelStore(pool.clone());
    let rows = store.list(&ServerId::parse("10").unwrap()).await.unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].state, PanelState::Active);
    assert_eq!(rows[0].message.as_ref().unwrap().as_str(), "900");
    assert_eq!(rows[0].picture.as_deref(), Some("u-panel"));
    let (_, items) = store
        .get(&rows[0].server, &rows[0].id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].label, "Moderation");
    assert!(items[0].risk.critical());

    let requests = api.received_requests().await.unwrap();
    let publish = requests
        .iter()
        .find(|request| request.url.path() == "/api/v1/channels/30/messages")
        .unwrap();
    let sent: serde_json::Value = serde_json::from_slice(&publish.body).unwrap();
    assert_eq!(sent["buttons"][0]["id"], "roles:pub:2:1:61", "{sent}");
    assert_eq!(sent["buttons"][0]["label"], "Moderation", "{sent}");
}

#[tokio::test]
async fn non_managers_cannot_open_or_forge_panel_administration() {
    let api = MockServer::start().await;
    let (roles, pool) = fixture(&api).await;
    let mut router = torero::Router::new();
    super::register(
        &mut router,
        roles.settings.clone(),
        pool.clone(),
        roles.client.clone(),
    )
    .unwrap();
    let denied = route(&router, interaction(1, "roles:panel", "42")).await;
    assert!(denied.to_string().contains("available"), "{denied}");

    let mut forged = interaction(2, "roles:panel:new", "20");
    forged["channel_id"] = json!("999");
    let reply = route(&router, forged).await;
    assert!(reply.to_string().contains("available"), "{reply}");
    assert!(
        PanelStore(pool)
            .list(&ServerId::parse("10").unwrap())
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn publication_refusal_and_missing_receipt_are_not_retried() {
    for (status, expected) in [
        (403u16, PanelState::Paused),
        (204u16, PanelState::Uncertain),
    ] {
        let api = MockServer::start().await;
        let response = ResponseTemplate::new(status);
        Mock::given(method("POST"))
            .and(path("/api/v1/channels/30/messages"))
            .respond_with(response)
            .expect(1)
            .mount(&api)
            .await;
        let (roles, pool) = fixture(&api).await;
        let store = PanelStore(pool.clone());
        let panel = make_panel(PanelMode::Toggle);
        let mut draft_panel = panel.clone();
        draft_panel.message = None;
        let server = roles
            .settings
            .admins
            .directory
            .server(&ServerId::parse("10").unwrap())
            .unwrap();
        let role = MatadorId::parse("60").unwrap();
        let items = vec![PanelItem {
            role: role.clone(),
            label: "Books".into(),
            risk: RoleRisk::inspect(&server, &role).unwrap(),
            position: 0,
        }];
        assert!(
            store
                .create(&draft_panel, &items, crate::app::session::now())
                .await
                .unwrap()
        );
        let (saved, items) = store
            .get(&draft_panel.server, &draft_panel.id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(saved.state, PanelState::Paused);
        let outcome = super::panel_admin::publish_or_update(&roles, &saved, &items)
            .await
            .unwrap();
        let state = sqlx::query_scalar::<_, String>(
            "SELECT state FROM role_panels WHERE server_id='10' AND panel_id='panel-1'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(state, expected.key());
        match (expected, outcome) {
            (PanelState::Paused, super::panel_admin::PublishOutcome::Paused)
            | (PanelState::Uncertain, super::panel_admin::PublishOutcome::Uncertain) => {}
            _ => panic!("unexpected publication outcome"),
        }
        assert_eq!(api.received_requests().await.unwrap().len(), 1);
    }
}

#[tokio::test]
async fn public_multi_select_aligns_roles_with_one_submission() {
    let api = MockServer::start().await;
    Mock::given(method("DELETE"))
        .and(path("/api/v1/servers/10/members/43/roles/60"))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&api)
        .await;
    Mock::given(method("PUT"))
        .and(path("/api/v1/servers/10/members/43/roles/61"))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&api)
        .await;
    let (roles, pool) = fixture(&api).await;
    let server = roles
        .settings
        .admins
        .directory
        .server(&ServerId::parse("10").unwrap())
        .unwrap();
    let panel = make_panel(PanelMode::Select);
    let items = ["60", "61"]
        .into_iter()
        .enumerate()
        .map(|(position, role)| {
            let role = MatadorId::parse(role).unwrap();
            PanelItem {
                label: if role.as_str() == "60" {
                    "Books"
                } else {
                    "Admin"
                }
                .into(),
                risk: RoleRisk::inspect(&server, &role).unwrap(),
                role,
                position: position as i64,
            }
        })
        .collect::<Vec<_>>();
    assert!(
        PanelStore(pool.clone())
            .create(&panel, &items, crate::app::session::now())
            .await
            .unwrap()
    );
    assert!(
        PanelStore(pool.clone())
            .attach_message(
                &panel,
                &MatadorId::parse("900").unwrap(),
                crate::app::session::now()
            )
            .await
            .unwrap()
    );
    let mut router = torero::Router::new();
    super::register(
        &mut router,
        roles.settings.clone(),
        pool.clone(),
        roles.client.clone(),
    )
    .unwrap();
    let mut click = interaction(1, "roles:pub:panel-1:1", "43");
    click["values"] = json!(["61"]);
    let reply = route(&router, click).await;
    assert!(reply.to_string().contains("Removed · Books"), "{reply}");
    assert!(reply.to_string().contains("Added · Admin"), "{reply}");
    assert_eq!(api.received_requests().await.unwrap().len(), 2);
}

#[tokio::test]
async fn api_refusal_is_recorded_without_a_retry() {
    let api = MockServer::start().await;
    Mock::given(method("PUT"))
        .and(path("/api/v1/servers/10/members/42/roles/60"))
        .respond_with(ResponseTemplate::new(403))
        .expect(1)
        .mount(&api)
        .await;
    let (roles, pool) = fixture(&api).await;
    let server = roles
        .settings
        .admins
        .directory
        .server(&ServerId::parse("10").unwrap())
        .unwrap();
    let role = MatadorId::parse("60").unwrap();
    let panel = make_panel(PanelMode::Toggle);
    let items = vec![PanelItem {
        role: role.clone(),
        label: "Books".into(),
        risk: RoleRisk::inspect(&server, &role).unwrap(),
        position: 0,
    }];
    assert!(
        PanelStore(pool.clone())
            .create(&panel, &items, crate::app::session::now())
            .await
            .unwrap()
    );
    assert!(
        PanelStore(pool.clone())
            .attach_message(
                &panel,
                &MatadorId::parse("900").unwrap(),
                crate::app::session::now()
            )
            .await
            .unwrap()
    );
    let mut router = torero::Router::new();
    super::register(
        &mut router,
        roles.settings.clone(),
        pool.clone(),
        roles.client.clone(),
    )
    .unwrap();
    let reply = route(&router, interaction(1, "roles:pub:panel-1:1:60", "42")).await;
    assert!(reply.to_string().contains("Refused by Matador"), "{reply}");
    assert_eq!(api.received_requests().await.unwrap().len(), 1);
    let outcome = sqlx::query_scalar::<_, String>(
        "SELECT outcome FROM role_events WHERE server_id='10' AND label='Books'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(outcome, "refused");
}

#[tokio::test]
async fn public_toggle_can_remove_a_role_the_member_already_has() {
    let api = MockServer::start().await;
    Mock::given(method("DELETE"))
        .and(path("/api/v1/servers/10/members/43/roles/60"))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&api)
        .await;
    let (roles, pool) = fixture(&api).await;
    let server = roles
        .settings
        .admins
        .directory
        .server(&ServerId::parse("10").unwrap())
        .unwrap();
    let role = MatadorId::parse("60").unwrap();
    let panel = make_panel(PanelMode::Toggle);
    let items = vec![PanelItem {
        role: role.clone(),
        label: "Books".into(),
        risk: RoleRisk::inspect(&server, &role).unwrap(),
        position: 0,
    }];
    assert!(
        PanelStore(pool.clone())
            .create(&panel, &items, crate::app::session::now())
            .await
            .unwrap()
    );
    assert!(
        PanelStore(pool.clone())
            .attach_message(
                &panel,
                &MatadorId::parse("900").unwrap(),
                crate::app::session::now()
            )
            .await
            .unwrap()
    );
    let mut router = torero::Router::new();
    super::register(
        &mut router,
        roles.settings.clone(),
        pool.clone(),
        roles.client.clone(),
    )
    .unwrap();
    let reply = route(&router, interaction(1, "roles:pub:panel-1:1:60", "43")).await;
    assert!(reply.to_string().contains("Removed · Books"), "{reply}");
    assert!(reply.to_string().contains("Confirmed"), "{reply}");
}

#[tokio::test]
async fn editing_an_uncertain_unpublished_panel_does_not_create_a_duplicate() {
    let api = MockServer::start().await;
    let (roles, pool) = fixture(&api).await;
    let server = roles
        .settings
        .admins
        .directory
        .server(&ServerId::parse("10").unwrap())
        .unwrap();
    let role = MatadorId::parse("60").unwrap();
    let mut panel = make_panel(PanelMode::Toggle);
    panel.state = PanelState::Uncertain;
    panel.message = None;
    let items = vec![PanelItem {
        role: role.clone(),
        label: "Books".into(),
        risk: RoleRisk::inspect(&server, &role).unwrap(),
        position: 0,
    }];
    assert!(
        PanelStore(pool.clone())
            .create(&panel, &items, crate::app::session::now())
            .await
            .unwrap()
    );
    sqlx::query("UPDATE role_panels SET state='uncertain',message_id=NULL WHERE server_id='10' AND panel_id='panel-1'")
        .execute(&pool)
        .await
        .unwrap();
    let mut router = torero::Router::new();
    super::register(
        &mut router,
        roles.settings.clone(),
        pool.clone(),
        roles.client.clone(),
    )
    .unwrap();

    route(&router, interaction(1, "roles:panel:edit:panel-1", "20")).await;
    let review = route(&router, interaction(2, "roles:panel:mode:1:toggle", "20")).await;
    assert!(
        review.to_string().contains("roles:panel:content:2"),
        "{review}"
    );
    let form = route(&router, interaction(3, "roles:panel:content:2", "20")).await;
    assert!(form.get("form").is_some(), "{form}");
    let mut submit = interaction(4, "roles:panel:form:3", "20");
    submit["options"] = json!({
        "title":"Choose books",
        "body":"Pick the roles you want."
    });
    let channels = route(&router, submit).await;
    let menu = channels["menus"][0]["id"].as_str().unwrap().to_owned();
    assert_eq!(menu, "roles:panel:channel-menu:4", "{channels}");
    let mut choose = interaction(5, &menu, "20");
    choose["values"] = json!(["30"]);
    route(&router, choose).await;
    let done = route(&router, interaction(6, "roles:panel:publish:5", "20")).await;
    assert!(
        done.to_string().contains("write was not confirmed"),
        "{done}"
    );
    assert!(api.received_requests().await.unwrap().is_empty());
    let (state, revision) = sqlx::query_as::<_, (String, i64)>(
        "SELECT state,revision FROM role_panels WHERE server_id='10' AND panel_id='panel-1'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!((state.as_str(), revision), ("uncertain", 2));
}

#[tokio::test]
async fn reserved_operational_roles_are_not_offered_in_the_wizard() {
    let api = MockServer::start().await;
    let (roles, pool) = fixture(&api).await;
    sqlx::query(
        "INSERT INTO verification_roles(server_id,owner_id,role_id,role_name,revision,approved_access)
         VALUES ('10','20','60','Books',1,'')",
    )
    .execute(&pool)
    .await
    .unwrap();
    let mut router = torero::Router::new();
    super::register(
        &mut router,
        roles.settings.clone(),
        pool.clone(),
        roles.client.clone(),
    )
    .unwrap();
    route(&router, interaction(1, "roles:panel:new", "20")).await;
    let picker = route(&router, interaction(2, "roles:panel:mode:1:toggle", "20")).await;
    let labels = picker["menus"][0]["choices"]
        .as_array()
        .unwrap()
        .iter()
        .map(|choice| choice["label"].as_str().unwrap().to_owned())
        .collect::<Vec<_>>();
    assert!(
        !labels.iter().any(|label| label.contains("Books")),
        "{labels:?}"
    );
    assert!(
        labels.iter().any(|label| label.contains("Admin")),
        "{labels:?}"
    );
}
