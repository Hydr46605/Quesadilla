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
use wiremock::matchers::{method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::github::{self, GitHub};
use super::store::Store;
use super::{SYNC_INTERVAL_SECONDS, UpdateChannel, Updates};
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

fn releases_payload() -> serde_json::Value {
    json!([
        {
            "tag_name":"v2.1.0",
            "name":"Quesadilla v2.1.0",
            "body":"### Second\n\n- Second feature\n  continues here.",
            "html_url":"https://github.com/Hydr46605/Quesadilla/releases/tag/v2.1.0",
            "published_at":"2026-12-29T10:00:00Z",
            "draft":false,
            "prerelease":false
        },
        {
            "tag_name":"v2.0.0",
            "name":"Quesadilla v2.0.0",
            "body":"### First\n\n- First feature\n  continues here.",
            "html_url":"https://github.com/Hydr46605/Quesadilla/releases/tag/v2.0.0",
            "published_at":"2026-12-28T10:00:00Z",
            "draft":false,
            "prerelease":false
        },
        {
            "tag_name":"v1.9.0",
            "name":"Old",
            "body":"- Not part of the 2.x sync.",
            "html_url":"https://github.com/Hydr46605/Quesadilla/releases/tag/v1.9.0",
            "published_at":"2026-12-20T10:00:00Z",
            "draft":false,
            "prerelease":false
        }
    ])
}

fn update(next_at: i64) -> UpdateChannel {
    UpdateChannel {
        server: ServerId::parse("10").unwrap(),
        channel: MatadorId::parse("30").unwrap(),
        owner: MatadorId::parse("20").unwrap(),
        enabled: true,
        revision: 0,
        next_at,
        lease_id: None,
        lease_until: None,
    }
}

fn ready() -> String {
    r#"{"t":"READY","d":{"me":{"id":"77"},"servers":[{"id":"10","owner_id":"20","name":"Fixture",
"channels":[{"id":"30","server_id":"10","name":"updates","kind":"text"}],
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

async fn fixture(api: &MockServer) -> (Updates, sqlx::AnyPool) {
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
        Updates {
            pool: pool.clone(),
            settings,
            client: Client::with_origin(app.base_url, app.token.clone()).unwrap(),
            github: GitHub::new(format!("{}/github", api.uri())),
            pending: Pending::new(),
        },
        pool,
    )
}

async fn configure(pool: &sqlx::AnyPool, now: i64) -> UpdateChannel {
    let store = Store(pool.clone());
    let update = update(now);
    assert!(store.configure(&update, now).await.unwrap());
    store.get(&update.server).await.unwrap().unwrap()
}

fn mount_github(api: &MockServer) -> impl Future<Output = ()> + '_ {
    Mock::given(method("GET"))
        .and(path("/github"))
        .respond_with(ResponseTemplate::new(200).set_body_json(releases_payload()))
        .mount(api)
}

#[test]
fn release_catalog_is_filtered_ordered_and_markers_are_exact() {
    let releases =
        github::parse_catalog(&serde_json::to_string(&releases_payload()).unwrap()).unwrap();
    assert_eq!(releases[0].tag, "v2.0.0");
    assert_eq!(releases[1].tag, "v2.1.0");
    assert_eq!(releases.len(), 2);
    assert_eq!(
        github::marker_tag("Quesadilla v2.1.0"),
        Some("v2.1.0".into())
    );
    assert_eq!(
        github::marker_tag("Quesadilla v2.1.0 — notes"),
        Some("v2.1.0".into())
    );
    assert_eq!(github::marker_tag("Quesadilla v1.9.0"), None);
    assert_eq!(github::marker_tag("re: Quesadilla v2.1.0"), None);
}

#[test]
fn release_payload_joins_wrapped_bullets_and_links_the_full_notes() {
    let releases =
        github::parse_catalog(&serde_json::to_string(&releases_payload()).unwrap()).unwrap();
    let payload = github::release_payload(&releases[0]).unwrap();
    let body = serde_json::to_value(&payload).unwrap();
    assert_eq!(body["content"], "Quesadilla v2.0.0");
    assert_eq!(body["cards"][0]["title"], "Quesadilla 2.0.0");
    let text = body["cards"][0]["fields"][1]["value"].as_str().unwrap();
    assert!(text.contains("First feature continues here."), "{text}");
    assert!(text.starts_with("```\n- First feature"), "{text}");
    assert!(!text.contains("continues\nhere"), "{text}");
    assert_eq!(body["buttons"][0]["url"], releases[0].url);
}

#[test]
fn release_payload_turns_markdown_links_into_readable_plain_text() {
    let payload = github::release_payload(&release(
        "### Links\n\n- See the [operator guide](https://example.com/docs) **today**.".into(),
    ))
    .unwrap();
    let body = serde_json::to_value(&payload).unwrap();
    let text = body.to_string();
    assert!(text.contains("See the operator guide today."), "{text}");
    assert!(!text.contains("https://example.com/docs"), "{text}");
    assert!(!text.contains("**"), "{text}");
}

#[test]
fn release_payload_preserves_existing_code_blocks() {
    let payload = github::release_payload(&release(
        "### Commands\n\n```sh\nquesadilla --check\n```\n\nUse the checked catalog.".into(),
    ))
    .unwrap();
    let body = serde_json::to_value(&payload).unwrap();
    let text = body.to_string();
    assert!(text.contains("quesadilla --check"), "{text}");
    assert!(text.contains("Use the checked catalog."), "{text}");
}

fn visible_card_len(card: &serde_json::Value) -> usize {
    ["title", "text", "footer"]
        .iter()
        .filter_map(|key| card[key].as_str())
        .map(|text| text.chars().count())
        .sum::<usize>()
        + card["fields"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|field| {
                field["name"]
                    .as_str()
                    .map_or(0, |text| text.chars().count())
                    + field["value"]
                        .as_str()
                        .map_or(0, |text| text.chars().count())
            })
            .sum::<usize>()
}

fn release(body: String) -> super::Release {
    super::Release {
        tag: "v2.0.0".into(),
        name: "Quesadilla v2.0.0".into(),
        body,
        url: "https://github.com/Hydr46605/Quesadilla/releases/tag/v2.0.0".into(),
        published_at: "2026-12-29T08:00:50Z".into(),
    }
}

#[test]
fn long_release_notes_are_split_into_bounded_cards() {
    let paragraph = "Starting Quesadilla no longer installs commands; run the explicit registration once before listening. ";
    let body = format!(
        "{}\n\n- First feature\n  continues here.\n\n- Second feature remains a complete bullet.",
        paragraph.repeat(14)
    );
    let payload = github::release_payload(&release(body)).unwrap();
    let body = serde_json::to_value(&payload).unwrap();
    let cards = body["cards"].as_array().unwrap();
    assert!(cards.len() > 1, "{body}");
    assert!(cards.len() <= 8, "{body}");
    for card in cards {
        assert!(visible_card_len(card) <= 850, "{card}");
        assert!(
            serde_json::to_string(card).unwrap().chars().count() <= 1000,
            "{card}"
        );
        for field in card["fields"].as_array().unwrap() {
            assert!(
                field["value"].as_str().unwrap().chars().count() <= 650,
                "{field}"
            );
        }
    }
    let text = body.to_string();
    assert!(text.contains("First feature continues here."), "{text}");
    assert!(
        text.contains("Second feature remains a complete bullet."),
        "{text}"
    );
    assert!(!text.contains("more part(s)"), "{text}");
}

#[test]
fn realistic_release_notes_fit_without_abbreviation() {
    let section = "### Improvements\n\n- The interface keeps the complete explanation visible while remaining readable in the release channel.\n- Owners can verify the exact behavior from the linked GitHub release when they need implementation details.\n\n";
    let payload = github::release_payload(&release(section.repeat(8))).unwrap();
    let body = serde_json::to_value(&payload).unwrap();
    let cards = body["cards"].as_array().unwrap();
    assert!(cards.len() <= 8, "{body}");
    assert!(!body.to_string().contains("abbreviated"), "{body}");
}

#[test]
fn oversized_release_notes_are_bounded_and_link_to_the_full_text() {
    let payload = github::release_payload(&release("lengthy ".repeat(1800))).unwrap();
    let body = serde_json::to_value(&payload).unwrap();
    let cards = body["cards"].as_array().unwrap();
    assert_eq!(cards.len(), 8, "{body}");
    for card in cards {
        assert!(visible_card_len(card) <= 850, "{card}");
    }
    let footer = cards.last().unwrap()["footer"].as_str().unwrap();
    assert!(footer.contains("abbreviated"), "{footer}");
    assert_eq!(
        body["buttons"][0]["url"],
        "https://github.com/Hydr46605/Quesadilla/releases/tag/v2.0.0"
    );
}

#[test]
fn empty_release_notes_still_have_a_bounded_card() {
    let payload = github::release_payload(&release(String::new())).unwrap();
    let body = serde_json::to_value(&payload).unwrap();
    assert_eq!(body["cards"].as_array().unwrap().len(), 1, "{body}");
    assert!(
        body.to_string()
            .contains("Release notes are available on GitHub."),
        "{body}"
    );
}

#[tokio::test]
async fn update_rows_round_trip_and_conditional_controls_work() {
    let pool = pool().await;
    let now = crate::app::session::now();
    let configured = configure(&pool, now).await;
    assert_eq!(configured.revision, 1);
    assert!(configured.enabled);
    assert_eq!(Store(pool.clone()).due(now, 4).await.unwrap().len(), 1);

    assert!(
        Store(pool.clone())
            .check_now(&configured.server, configured.revision, now + 1)
            .await
            .unwrap()
    );
    assert!(
        !Store(pool.clone())
            .check_now(&configured.server, configured.revision, now + 2)
            .await
            .unwrap()
    );
    let current = Store(pool.clone())
        .get(&configured.server)
        .await
        .unwrap()
        .unwrap();
    assert!(
        Store(pool.clone())
            .set_enabled(&configured.server, current.revision, false, now + 3)
            .await
            .unwrap()
    );
    assert!(
        Store(pool.clone())
            .due(now + 4, 4)
            .await
            .unwrap()
            .is_empty()
    );

    Store(pool.clone())
        .remember_post(&configured.server, "v2.0.0", Some("900"), now - 500)
        .await
        .unwrap();
    Store(pool.clone())
        .remember_post(&configured.server, "v2.0.0", Some("999"), now)
        .await
        .unwrap();
    assert_eq!(
        Store(pool.clone())
            .latest_posted_at(&configured.server)
            .await
            .unwrap(),
        Some(now - 500)
    );
}

#[tokio::test]
async fn empty_channel_publishes_the_oldest_missing_release_once() {
    let api = MockServer::start().await;
    mount_github(&api).await;
    Mock::given(method("GET"))
        .and(path("/api/v1/channels/30/messages"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
        .mount(&api)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/v1/channels/30/messages"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({"id":"901","channel_id":"30"})),
        )
        .mount(&api)
        .await;
    let (updates, pool) = fixture(&api).await;
    let now = crate::app::session::now();
    let configured = configure(&pool, now).await;

    updates.sweep().await.unwrap();

    let posts = Store(pool.clone())
        .posted_tags(&configured.server)
        .await
        .unwrap();
    assert_eq!(posts, ["v2.0.0"]);
    let saved = Store(pool.clone())
        .get(&configured.server)
        .await
        .unwrap()
        .unwrap();
    assert!(
        saved.next_at >= now + SYNC_INTERVAL_SECONDS - 1,
        "{saved:?}"
    );
    let requests = api.received_requests().await.unwrap();
    let posts_sent = requests
        .iter()
        .filter(|request| {
            request.method == "POST" && request.url.path() == "/api/v1/channels/30/messages"
        })
        .collect::<Vec<_>>();
    assert_eq!(posts_sent.len(), 1);
    let body: serde_json::Value = serde_json::from_slice(&posts_sent[0].body).unwrap();
    assert_eq!(body["content"], "Quesadilla v2.0.0");
}

#[tokio::test]
async fn bot_authored_markers_count_but_forged_markers_do_not() {
    let api = MockServer::start().await;
    mount_github(&api).await;
    let history = json!([
        {"id":"900","channel_id":"30","content":"Quesadilla v2.0.0","author":{"id":"77"}},
        {"id":"899","channel_id":"30","content":"Quesadilla v2.1.0","author":{"id":"42"}}
    ]);
    Mock::given(method("GET"))
        .and(path("/api/v1/channels/30/messages"))
        .respond_with(ResponseTemplate::new(200).set_body_json(history))
        .mount(&api)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v1/channels/30/messages"))
        .and(query_param("before", "899"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
        .mount(&api)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/v1/channels/30/messages"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({"id":"902","channel_id":"30"})),
        )
        .mount(&api)
        .await;
    let (updates, pool) = fixture(&api).await;
    let now = crate::app::session::now();
    let configured = configure(&pool, now).await;
    Store(pool.clone())
        .remember_post(
            &configured.server,
            "v2.0.0",
            Some("900"),
            now - SYNC_INTERVAL_SECONDS - 1,
        )
        .await
        .unwrap();

    updates.sweep().await.unwrap();

    let posts = Store(pool.clone())
        .posted_tags(&configured.server)
        .await
        .unwrap();
    assert!(posts.contains(&"v2.0.0".to_owned()));
    assert!(posts.contains(&"v2.1.0".to_owned()));
    let requests = api.received_requests().await.unwrap();
    let bodies = requests
        .iter()
        .filter(|request| request.method == "POST")
        .map(|request| serde_json::from_slice::<serde_json::Value>(&request.body).unwrap())
        .collect::<Vec<_>>();
    assert_eq!(bodies.len(), 1);
    assert_eq!(bodies[0]["content"], "Quesadilla v2.1.0");
}

#[tokio::test]
async fn retry_scans_before_repeating_an_uncertain_release_post() {
    let api = MockServer::start().await;
    mount_github(&api).await;
    Mock::given(method("GET"))
        .and(path("/api/v1/channels/30/messages"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
        .up_to_n_times(1)
        .mount(&api)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v1/channels/30/messages"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            {"id":"901","channel_id":"30","content":"Quesadilla v2.0.0","author":{"id":"77"}}
        ])))
        .mount(&api)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v1/channels/30/messages"))
        .and(query_param("before", "901"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
        .mount(&api)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/v1/channels/30/messages"))
        .respond_with(ResponseTemplate::new(500))
        .mount(&api)
        .await;
    let (updates, pool) = fixture(&api).await;
    let now = crate::app::session::now();
    let configured = configure(&pool, now).await;

    updates.sweep().await.unwrap();
    sqlx::query(
        "UPDATE update_channels SET next_at=$1,lease_id=NULL,lease_until=NULL WHERE server_id='10'",
    )
    .bind(now)
    .execute(&pool)
    .await
    .unwrap();
    updates.sweep().await.unwrap();

    let posts = Store(pool.clone())
        .posted_tags(&configured.server)
        .await
        .unwrap();
    assert_eq!(posts, ["v2.0.0"]);
    let post_count = api
        .received_requests()
        .await
        .unwrap()
        .iter()
        .filter(|request| {
            request.method == "POST" && request.url.path() == "/api/v1/channels/30/messages"
        })
        .count();
    assert_eq!(
        post_count, 1,
        "the uncertain write must not be repeated blindly"
    );
}

fn interaction(id: u32, name: &str) -> serde_json::Value {
    let kind = if name.contains(":channel:") {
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
async fn owner_can_configure_pause_and_check_the_update_channel() {
    let api = MockServer::start().await;
    mount_github(&api).await;
    let (updates, pool) = fixture(&api).await;
    let mut router = torero::Router::new();
    let settings = updates.settings.clone();
    super::install(
        &mut router,
        settings,
        pool.clone(),
        updates.client.clone(),
        updates.github.clone(),
    )
    .unwrap();

    let home = route(&router, interaction(1, "updates")).await;
    assert!(home.to_string().contains("Bot updates"), "{home}");
    let picker = route(&router, interaction(2, "updates:new")).await;
    let channel_menu = picker["menus"][0]["id"].as_str().unwrap().to_owned();
    assert_eq!(channel_menu, "updates:channel:2", "{picker}");

    let mut choose = interaction(3, &channel_menu);
    choose["values"] = json!(["30"]);
    let review = route(&router, choose).await;
    assert!(review.to_string().contains("seven minutes"), "{review}");
    let confirm = review["buttons"]
        .as_array()
        .unwrap()
        .iter()
        .find(|button| button["label"] == "Enable bot updates")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(confirm, "updates:confirm:3");
    let saved = route(&router, interaction(4, &confirm)).await;
    assert!(saved.to_string().contains("Bot updates enabled"), "{saved}");

    let configured = Store(pool.clone())
        .get(&ServerId::parse("10").unwrap())
        .await
        .unwrap()
        .unwrap();
    assert!(configured.enabled);
    let home = route(&router, interaction(5, "updates")).await;
    assert!(home.to_string().contains("Check now"), "{home}");
    let paused = route(
        &router,
        interaction(6, &format!("updates:pause:{}", configured.revision)),
    )
    .await;
    assert!(paused.to_string().contains("Paused"), "{paused}");
}
