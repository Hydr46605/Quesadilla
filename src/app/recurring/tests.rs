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

use super::store::Store;
use super::{Mention, Post, PostState, Recurring, valid_interval, valid_text};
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

fn post(next_at: i64) -> Post {
    Post {
        server: ServerId::parse("10").unwrap(),
        id: "post-1".into(),
        channel: MatadorId::parse("30").unwrap(),
        owner: MatadorId::parse("20").unwrap(),
        title: "Server news".into(),
        body: "Remember the event.".into(),
        picture: None,
        color: Some("#8a7cff".into()),
        mention: Mention::Here,
        interval_seconds: 3600,
        state: PostState::Active,
        next_at,
        lease_id: None,
        lease_until: None,
        last_posted_at: None,
        last_message_id: None,
        revision: 1,
    }
}

#[tokio::test]
async fn recurring_rows_round_trip_and_schedule_once_after_recovery() {
    let pool = pool().await;
    let store = Store(pool.clone());
    let post = post(100);
    assert!(store.create(&post, 50).await.unwrap());
    let loaded = store.get(&post.server, &post.id).await.unwrap().unwrap();
    assert_eq!(loaded.mention, Mention::Here);
    assert_eq!(loaded.interval_seconds, 3600);
    assert_eq!(store.due(99, 8).await.unwrap().len(), 0);
    assert_eq!(store.due(100, 8).await.unwrap().len(), 1);

    assert!(store.lease(&loaded, "lease", 220, 100).await.unwrap());
    assert!(
        store
            .complete(&loaded, "lease", Some("901"), 100)
            .await
            .unwrap()
    );
    let saved = store.get(&post.server, &post.id).await.unwrap().unwrap();
    assert_eq!(saved.next_at, 3700);
    assert_eq!(saved.last_posted_at, Some(100));
    assert_eq!(saved.last_message_id.as_deref(), Some("901"));
    assert_eq!(store.due(3699, 8).await.unwrap().len(), 0);
}

#[tokio::test]
async fn expired_recurring_lease_becomes_manual_check_instead_of_retrying() {
    let pool = pool().await;
    let store = Store(pool.clone());
    let mut post = post(100);
    post.lease_id = Some("lost".into());
    post.lease_until = Some(150);
    assert!(store.create(&post, 50).await.unwrap());
    sqlx::query(
        "UPDATE recurring_posts SET lease_id='lost',lease_until=150 WHERE post_id='post-1'",
    )
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(store.expire_interrupted(151).await.unwrap(), 1);
    let saved = store.get(&post.server, &post.id).await.unwrap().unwrap();
    assert_eq!(saved.state, PostState::Uncertain);
    assert!(store.due(200, 8).await.unwrap().is_empty());
}

#[test]
fn recurring_content_validation_and_payload_are_explicit() {
    assert!(valid_text("Title", "Body\nwith lines"));
    assert!(!valid_text("", "Body"));
    assert!(!valid_text("Title", "Body with @everyone"));
    assert!(valid_interval(30));
    assert!(valid_interval(10080));
    assert!(!valid_interval(29));
    assert!(!valid_interval(10081));

    let payload = post(0).payload().unwrap();
    let body = serde_json::to_value(payload).unwrap();
    assert_eq!(body["content"], "@here");
    assert_eq!(body["cards"][0]["title"], "Server news");
    assert!(!body["cards"][0]["text"].as_str().unwrap().contains('@'));
}

fn ready() -> String {
    r#"{"t":"READY","d":{"me":{"id":"77"},"servers":[{"id":"10","owner_id":"20","name":"Fixture",
"channels":[{"id":"30","server_id":"10","name":"general","kind":"text"}],
"roles":[{"id":"10","server_id":"10","name":"everyone","permissions":"1024"},{"id":"62","server_id":"10","name":"Bot","permissions":"12"}],
"members":[{"user":{"id":"20"},"server_id":"10","roles":[]},{"user":{"id":"77","bot":true},"server_id":"10","roles":["62"]}]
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

async fn fixture(api: &MockServer) -> (Recurring, sqlx::AnyPool) {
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
        Recurring {
            pool: pool.clone(),
            settings,
            client: Client::with_origin(app.base_url, app.token).unwrap(),
            pending: Pending::new(),
        },
        pool,
    )
}

#[tokio::test]
async fn worker_publishes_a_due_post_and_records_the_receipt() {
    let api = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/v1/channels/30/messages"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({"id":"901","channel_id":"30"})),
        )
        .mount(&api)
        .await;
    let (recurring, pool) = fixture(&api).await;
    let store = Store(pool.clone());
    let now = crate::app::session::now();
    let mut post = post(now - 1);
    post.next_at = now - 1;
    assert!(store.create(&post, now - 10).await.unwrap());

    recurring.sweep().await.unwrap();

    let saved = store.get(&post.server, &post.id).await.unwrap().unwrap();
    assert_eq!(saved.state, PostState::Active);
    assert_eq!(saved.last_message_id.as_deref(), Some("901"));
    assert!(saved.next_at > now);
    let requests = api.received_requests().await.unwrap();
    assert_eq!(requests.len(), 1);
    let body: serde_json::Value = serde_json::from_slice(&requests[0].body).unwrap();
    assert_eq!(body["content"], "@here");
}

#[tokio::test]
async fn worker_marks_api_refusal_blocked_and_uncertain_write_manual() {
    let api = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/v1/channels/30/messages"))
        .respond_with(ResponseTemplate::new(403))
        .mount(&api)
        .await;
    let (recurring, pool) = fixture(&api).await;
    let store = Store(pool.clone());
    let now = crate::app::session::now();
    let mut post = post(now - 1);
    assert!(store.create(&post, now - 10).await.unwrap());
    recurring.sweep().await.unwrap();
    let saved = store.get(&post.server, &post.id).await.unwrap().unwrap();
    assert_eq!(saved.state, PostState::Blocked);

    let api = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/v1/channels/30/messages"))
        .respond_with(ResponseTemplate::new(500))
        .mount(&api)
        .await;
    let (recurring, pool) = fixture(&api).await;
    let store = Store(pool.clone());
    let now = crate::app::session::now();
    post.next_at = now - 1;
    assert!(store.create(&post, now - 10).await.unwrap());
    recurring.sweep().await.unwrap();
    let saved = store.get(&post.server, &post.id).await.unwrap().unwrap();
    assert_eq!(saved.state, PostState::Uncertain);
}

fn interaction(id: u32, name: &str) -> serde_json::Value {
    let kind = if name.starts_with("posts:form:")
        || name.starts_with("posts:color:")
        || name.starts_with("posts:picture:")
    {
        "form"
    } else if name.contains(":channel:")
        || name.contains(":mention:")
        || name.contains(":role:")
        || name == "posts:open-menu"
    {
        "menu"
    } else {
        "button"
    };
    json!({"id":id.to_string(),"token":"fixture","kind":kind,"name":name,
        "server_id":"10","channel_id":"30","person_id":"20","permissions":"1"})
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

#[tokio::test]
async fn owner_can_complete_the_recurring_post_wizard() {
    let api = MockServer::start().await;
    let (recurring, pool) = fixture(&api).await;
    let mut router = torero::Router::new();
    let settings = recurring.settings.clone();
    super::register(
        &mut router,
        settings,
        pool.clone(),
        recurring.client.clone(),
    )
    .unwrap();

    let home = route(&router, interaction(1, "posts")).await;
    assert!(home.to_string().contains("Recurring posts"), "{home}");
    let picker = route(&router, interaction(2, "posts:new")).await;
    let channel_menu = picker["menus"][0]["id"].as_str().unwrap().to_owned();
    assert_eq!(channel_menu, "posts:channel:2", "{picker}");

    let mut choose = interaction(3, &channel_menu);
    choose["values"] = json!(["30"]);
    let form = route(&router, choose).await;
    assert!(form.get("form").is_some(), "{form}");
    let fields = form["form"]["fields"].as_array().unwrap();
    assert_eq!(fields.len(), 3, "{form}");
    assert!(!form.to_string().contains("optional"), "{form}");

    let mut submit = interaction(4, "posts:form:3");
    submit["options"] = json!({
        "title":"Server news",
        "body":"Remember the event.",
        "minutes":"60"
    });
    let mention = route(&router, submit).await;
    let mention_menu = mention["menus"][0]["id"].as_str().unwrap().to_owned();
    assert_eq!(mention_menu, "posts:mention:4", "{mention}");

    let mut everyone = interaction(5, &mention_menu);
    everyone["values"] = json!(["everyone"]);
    let preview = route(&router, everyone).await;
    assert!(
        preview.to_string().contains("can notify many people"),
        "{preview}"
    );
    let color_button = preview["buttons"]
        .as_array()
        .unwrap()
        .iter()
        .find(|button| button["label"] == "Card color")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(color_button, "posts:color-form:5");

    let color_form = route(&router, interaction(6, &color_button)).await;
    assert_eq!(color_form["form"]["id"], "posts:color:6", "{color_form}");
    let mut color = interaction(7, "posts:color:6");
    color["options"] = json!({"value":"#8A7CFF"});
    let preview = route(&router, color).await;
    let picture_button = preview["buttons"]
        .as_array()
        .unwrap()
        .iter()
        .find(|button| button["label"] == "Image")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(picture_button, "posts:picture-form:7");
    let picture_form = route(&router, interaction(8, &picture_button)).await;
    assert_eq!(
        picture_form["form"]["id"], "posts:picture:8",
        "{picture_form}"
    );
    let mut empty_picture = interaction(9, "posts:picture:8");
    empty_picture["options"] = json!({"picture":""});
    let preview = route(&router, empty_picture).await;
    let confirm = preview["buttons"]
        .as_array()
        .unwrap()
        .iter()
        .find(|button| button["label"] == "Create recurring post")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(confirm, "posts:confirm:9");

    let saved = route(&router, interaction(10, &confirm)).await;
    assert!(
        saved.to_string().contains("Recurring post saved"),
        "{saved}"
    );
    let post = Store(pool)
        .get(&ServerId::parse("10").unwrap(), "2")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(post.mention, Mention::Everyone);
    assert_eq!(post.interval_seconds, 3600);
    assert_eq!(post.color.as_deref(), Some("#8a7cff"));
    assert_eq!(post.picture, None);
}
