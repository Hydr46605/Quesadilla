use super::*;
use crate::app::{automod, moderation, tickets, utility};
use wiremock::matchers::query_param;

fn music_router(store: &Store, api: &MockServer) -> Router {
    let mut settings = config(None).servers.unwrap();
    settings.lastfm_key = Some("fixture-key".into());
    let mut router = Router::new();
    crate::app::lastfm::install(&mut router, Arc::new(settings), store.pool(), api.uri()).unwrap();
    router
}

#[tokio::test]
async fn lastfm_consent_is_private_scoped_and_survives_restarts() {
    let api = MockServer::start().await;
    Mock::given(method("GET")).and(query_param("user", "Ada"))
        .and(query_param("method", "user.getrecenttracks"))
        .and(query_param("api_key", "fixture-key"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"recenttracks":{
            "@attr":{"user":"ada","total":"42"},
            "track":[{"name":"Starlight","artist":{"#text":"@all"},"@attr":{"nowplaying":"true"}},
                     {"name":"Moonrise","artist":{"#text":"Sky"},"date":{"uts":"1234"}}]
        }}))).expect(2).mount(&api).await;
    let store = Store::open("sqlite::memory:").await.unwrap();
    let router = music_router(&store, &api);
    let mut request = event(10, "lastfm", "42");
    request["options"] = json!({"user":"Ada"});
    let preview = route(&router, request).await;
    assert_eq!(preview["cards"][0]["fields"][0]["name"], "Now playing");
    assert!(preview.to_string().contains("Moonrise"));
    assert!(!preview.to_string().contains("@all"));
    assert!(!preview.to_string().contains("fixture-key"));
    let save = preview["buttons"][0]["id"].as_str().unwrap();
    assert!(
        route(&router, event(11, "lastfm", "42"))
            .await
            .to_string()
            .contains("user:NAME")
    );
    assert!(
        route(&router, event(12, save, "43"))
            .await
            .to_string()
            .contains("Refresh required")
    );
    let result = route(&router, event(13, save, "42")).await;
    let forget = result["buttons"][1]["id"].as_str().unwrap();
    let restarted = music_router(&store, &api);
    let mut other_server = event(14, "lastfm", "42");
    other_server["server_id"] = json!("11");
    assert!(
        route(&restarted, other_server)
            .await
            .to_string()
            .contains("user:NAME")
    );
    assert!(
        route(&restarted, event(15, forget, "43"))
            .await
            .to_string()
            .contains("Refresh required")
    );
    assert!(
        route(&restarted, event(16, "music:refresh", "42"))
            .await
            .to_string()
            .contains("Starlight")
    );
    assert!(
        route(&restarted, event(17, forget, "42"))
            .await
            .to_string()
            .contains("Profile removed")
    );
    assert!(
        route(&router, event(18, save, "42"))
            .await
            .to_string()
            .contains("Refresh required")
    );
    assert!(
        route(&router, event(19, "lastfm", "42"))
            .await
            .to_string()
            .contains("user:NAME")
    );
}

#[tokio::test]
async fn lastfm_refuses_redirects_oversized_data_and_mismatched_users() {
    let store = Store::open("sqlite::memory:").await.unwrap();
    let trap = MockServer::start().await;
    for response in [
        ResponseTemplate::new(302).insert_header("Location", trap.uri().as_str()),
        ResponseTemplate::new(200).set_body_bytes(vec![b' '; 100_000]),
        ResponseTemplate::new(200).set_body_json(
            json!({"recenttracks":{"track":[],"@attr":{"user":"other","total":"1"}}}),
        ),
        ResponseTemplate::new(429).set_body_string("private-marker"),
    ] {
        let api = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(response)
            .expect(1)
            .mount(&api)
            .await;
        let router = music_router(&store, &api);
        let mut req = event(1, "lastfm", "42");
        req["options"] = json!({"user":"Ada"});
        let response = route(&router, req).await;
        assert!(response.to_string().contains("Can't read"));
        assert!(!response.to_string().contains("private-marker"));
        assert!(response.get("buttons").is_none());
    }
    assert!(trap.received_requests().await.unwrap().is_empty());
}

fn ticket_router(store: &Store) -> Router {
    ticket_router_at(store, "http://127.0.0.1:1")
}

fn ticket_router_at(store: &Store, origin: &str) -> Router {
    let app = config(Some(origin));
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

#[tokio::test]
async fn ticket_panels_keep_categories_separate_and_staff_notes_private() {
    let store = Store::open("sqlite::memory:").await.unwrap();
    let r = ticket_router(&store);
    let panel = route(&r, event(1, "desk:topics", "42")).await;
    assert_eq!(panel["buttons"][1]["label"], "Report");
    assert!(panel.get("update").is_none());
    let preview = route(&r, event(2, "desk:edit:preview", "20")).await;
    assert!(!preview.to_string().contains("Publish here"));
    let form = route(&r, event(3, "desk:open:10:0:1", "42")).await;
    assert_eq!(
        form["form"]["fields"][1]["label"],
        "What happened, where and when?"
    );
    route(&r, event(4, "desk:edit:write:1", "20")).await;
    let mut edit = event(5, "desk:submit:4", "20");
    edit["options"] = json!({"label":"Safety","hint":"Private report","question":"What happened?"});
    let saved = route(&r, edit).await;
    assert!(saved.to_string().contains("Safety"));
    assert_eq!(
        route(&r, create(6, 3, "42")).await["cards"][0]["title"],
        "Ticket not opened"
    );
    let stale = route(&r, event(7, "desk:open:10:0:1", "42")).await;
    assert_eq!(stale["buttons"][1]["label"], "Safety");
    assert!(
        route(&r, event(8, "desk:open:11:1:1", "42"))
            .await
            .get("form")
            .is_none()
    );
    for i in [0, 1] {
        route(&r, event(10 + i, &format!("desk:open:10:1:{i}"), "42")).await;
        let answer = route(&r, create(12 + i, 10 + i, "42")).await;
        assert!(
            answer["cards"][0]["title"]
                .as_str()
                .unwrap()
                .starts_with(&format!("#{}", i + 1))
        );
    }
    let priority = route(&r, event(14, "desk:work:priority:11:1:2", "20")).await;
    assert!(priority.to_string().contains("Urgent"));
    let queue = route(&r, event(15, "desk:list:urgent:open:0", "20")).await;
    assert_eq!(queue["cards"].as_array().unwrap().len(), 2);
    assert!(queue.to_string().contains("Safety"));
    assert!(queue.to_string().contains("desk:summary"));
    let summary = route(&r, event(151, "desk:summary", "20")).await;
    let fields = &summary["cards"][0]["fields"];
    assert_eq!(fields[0]["value"], "2");
    assert_eq!(fields[4]["value"], "1");
    assert!(!summary.to_string().contains("Private problem"));
    assert!(summary.to_string().contains("desk:list:urgent:open:0"));
    let mut other = event(152, "desk:summary", "20");
    other["server_id"] = json!("11");
    assert_eq!(
        route(&r, other).await["cards"][0]["fields"][0]["value"],
        "0"
    );
    route(&r, event(16, "desk:work:note:11:2", "20")).await;
    let mut note = event(17, "desk:submit:16", "20");
    note["options"] = json!({"note":"secret-staff-only"});
    assert!(
        route(&r, note)
            .await
            .to_string()
            .contains("secret-staff-only")
    );
    for name in [
        "desk:view:11:0",
        "desk:work:notes:11:0",
        "desk:work:tools:11",
        "desk:list:urgent:open:0",
        "desk:edit:team",
        "desk:summary",
    ] {
        let answer = route(&r, event(18, name, "42")).await;
        assert!(!answer.to_string().contains("secret-staff-only"));
        if name != "desk:view:11:0" {
            assert_eq!(answer["cards"][0]["title"], "Access unavailable");
        }
    }
    route(&r, event(19, "desk:close:11:2", "42")).await;
    route(&r, event(20, "desk:confirm:19", "42")).await;
    let summary = route(&r, event(153, "desk:summary", "20")).await;
    assert_eq!(summary["cards"][0]["fields"][0]["value"], "1");
    assert!(!summary.to_string().contains("desk:list:urgent:open:0"));
    let rating = route(&r, event(21, "desk:work:rate:11:3:5", "42")).await;
    assert!(rating.to_string().contains("5/5"));
    let other = route(&r, event(22, "desk:work:rate:11:3:1", "43")).await;
    assert!(!other.to_string().contains("5/5"));
}

#[tokio::test]
async fn compact_panel_rejects_hidden_topics_and_ambiguous_submissions() {
    let store = Store::open("sqlite::memory:").await.unwrap();
    let router = ticket_router(&store);
    route(&router, event(1, "desk:edit:layout:0", "20")).await;
    route(&router, event(2, "desk:edit:toggle:1:1", "20")).await;
    let panel = route(&router, event(3, "desk:topics", "42")).await;
    let menu = &panel["menus"][0];
    assert_eq!(menu["choices"].as_array().unwrap().len(), 2);
    assert_eq!(menu["choices"][1]["label"], "Appeal");
    let mut choice = event(4, menu["id"].as_str().unwrap(), "42");
    choice["kind"] = json!("menu");
    for values in [json!([]), json!(["1"]), json!(["0", "2"]), json!(["8"])] {
        choice["values"] = values;
        assert!(route(&router, choice.clone()).await.get("form").is_none());
    }
    choice["values"] = json!(["2"]);
    assert_eq!(route(&router, choice).await["form"]["title"], "Appeal");
}

#[tokio::test]
async fn alerts_require_consent_and_never_copy_private_ticket_fields() {
    let http = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/v1/dms"))
        .and(body_json(json!({"users":["20"]})))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({"id":"80"})))
        .expect(1)
        .mount(&http)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/v1/channels/80/messages"))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&http)
        .await;
    let store = Store::open("sqlite::memory:").await.unwrap();
    let router = ticket_router_at(&store, &http.uri());
    route(&router, event(1, "desk:alerts:0", "20")).await;
    route(&router, event(2, "desk:new", "42")).await;
    route(&router, create(3, 2, "42")).await;
    route(&router, event(4, "desk:new", "43")).await;
    route(&router, create(5, 4, "43")).await;
    tokio::time::timeout(Duration::from_secs(2), async {
        while http.received_requests().await.unwrap().len() < 2 {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    for request in http.received_requests().await.unwrap() {
        let body = String::from_utf8(request.body).unwrap();
        assert!(
            !body.contains("private-marker")
                && !body.contains("Private problem")
                && !body.contains("42")
        );
    }
}

fn event(id: u32, name: &str, person: &str) -> Value {
    let mut e = interaction(id, name);
    e["person_id"] = json!(person);
    e["kind"] = json!(if name.starts_with("desk:submit:") {
        "form"
    } else if name.contains(':') || matches!(name, "desk" | "filters" | "moderate") {
        "button"
    } else {
        "command"
    });
    e
}

fn create(id: u32, nonce: u32, person: &str) -> Value {
    let mut e = event(id, &format!("desk:submit:{nonce}"), person);
    e["options"] = json!({"subject":"Private problem","body":"private-marker @all"});
    e
}

#[tokio::test]
async fn faq_replies_require_assignment_and_current_publication() {
    let store = Store::open("sqlite::memory:").await.unwrap();
    let r = ticket_router(&store);
    let denied = route(&r, event(1, "desk:faq:new", "42")).await;
    assert!(denied.get("form").is_none());
    route(&r, event(2, "desk:faq:new", "20")).await;
    let mut draft = event(3, "desk:submit:2", "20");
    draft["options"] = json!({"title":"Book club","answer":"Thursday at eight"});
    let preview = route(&r, draft).await;
    assert!(preview.to_string().contains("Thursday"));
    assert!(
        route(&r, event(4, "faq", "42"))
            .await
            .get("menus")
            .is_none()
    );
    route(&r, event(5, "desk:confirm:3", "20")).await;
    let mut search = event(6, "faq", "42");
    search["options"] = json!({"search":"THURSDAY"});
    assert_eq!(
        route(&r, search.clone()).await["menus"][0]["choices"][0]["label"],
        "Book club"
    );
    search["server_id"] = json!("11");
    assert!(!route(&r, search).await.to_string().contains("Book club"));
    route(&r, event(7, "desk:new", "42")).await;
    route(&r, create(8, 7, "42")).await;
    route(&r, event(9, "desk:claim:7:1", "20")).await;
    let mut choose = event(10, "desk:answers:7:2", "21");
    choose["kind"] = json!("menu");
    choose["values"] = json!(["1"]);
    assert_eq!(
        route(&r, choose.clone()).await["cards"][0]["title"],
        "Access unavailable"
    );
    choose["person_id"] = json!("20");
    choose["id"] = json!("11");
    assert!(
        route(&r, choose.clone())
            .await
            .to_string()
            .contains("Send answer")
    );
    route(&r, event(12, "desk:faq:edit:1:1", "21")).await;
    let mut change = event(13, "desk:submit:12", "21");
    change["options"] = json!({"title":"Book club","answer":"Friday at six"});
    route(&r, change).await;
    route(&r, event(14, "desk:confirm:13", "21")).await;
    route(&r, event(15, "desk:confirm:11", "20")).await;
    assert!(
        !route(&r, event(16, "desk:view:7:0", "42"))
            .await
            .to_string()
            .contains("Thursday")
    );
    choose["id"] = json!("17");
    assert!(route(&r, choose).await.to_string().contains("Friday"));
    route(&r, event(18, "desk:confirm:17", "20")).await;
    route(&r, event(19, "desk:faq:hide:1:2", "21")).await;
    route(&r, event(20, "desk:confirm:19", "21")).await;
    assert!(
        route(&r, event(21, "faq", "42"))
            .await
            .get("menus")
            .is_none()
    );
    assert!(
        route(&r, event(22, "desk:view:7:0", "42"))
            .await
            .to_string()
            .contains("Friday")
    );
}

#[tokio::test]
async fn tickets_survive_router_replacement_and_reject_cross_scope_actions() {
    let store = Store::open("sqlite::memory:").await.unwrap();
    ticket_lifecycle(&store, &store).await;
}

pub(super) async fn ticket_lifecycle(store: &Store, reopened: &Store) {
    let a = ticket_router(store);
    let b = ticket_router(reopened);
    let form = route(&a, event(1, "desk:new", "42")).await;
    assert_eq!(form["form"]["id"], "desk:submit:1");
    let mut foreign = create(2, 1, "42");
    foreign["channel_id"] = json!("31");
    assert!(
        !route(&a, foreign)
            .await
            .to_string()
            .contains("private-marker")
    );
    route(&b, event(3, "desk:new", "42")).await;
    let created = route(&a, create(4, 1, "42")).await;
    assert!(created.to_string().contains("private-marker"));
    assert!(!created.to_string().contains("@all"));
    assert_eq!(
        route(&b, create(5, 3, "42")).await["cards"][0]["title"],
        "Ticket not opened"
    );
    assert!(
        !route(&a, create(6, 1, "42"))
            .await
            .to_string()
            .contains("private-marker")
    );
    drop(a);
    for (server, person, button) in [
        ("10", "43", "desk:view:1:0"),
        ("11", "20", "desk:view:1:0"),
        ("10", "43", "desk:list:queue:open:0"),
        ("10", "43", "desk:claim:1:1"),
        ("10", "43", "desk:intake:0"),
        ("10", "42", "desk:claim:1:1"),
    ] {
        let mut other = event(7, button, person);
        other["server_id"] = json!(server);
        let answer = route(&b, other).await;
        assert!(!answer.to_string().contains("private-marker"));
        assert_eq!(answer["cards"][0]["title"], "Access unavailable");
    }
    let c = ticket_router(store);
    let (first, second) = tokio::join!(
        route(&b, event(8, "desk:claim:1:1", "20")),
        route(&c, event(9, "desk:claim:1:1", "21"))
    );
    let won = |v: &Value| v.to_string().contains("Ticket claimed.");
    assert_ne!(won(&first), won(&second));
    let (staff, other) = if won(&first) {
        ("20", "21")
    } else {
        ("21", "20")
    };
    assert!(
        route(&b, event(10, "desk:reply:1:2", other))
            .await
            .get("form")
            .is_none()
    );
    let form = route(&b, event(11, "desk:reply:1:2", staff)).await;
    assert_eq!(form["form"]["id"], "desk:submit:11");
    let mut reply = event(12, "desk:submit:11", staff);
    reply["options"] = json!({"body":"Please try again"});
    assert!(
        route(&b, reply)
            .await
            .to_string()
            .contains("Please try again")
    );
    let confirm = route(&b, event(13, "desk:close:1:3", "42")).await;
    assert!(confirm.to_string().contains("desk:confirm:13"));
    assert!(
        !route(&b, event(14, "desk:confirm:13", "43"))
            .await
            .to_string()
            .contains("Ticket closed.")
    );
    assert!(
        route(&b, event(15, "desk:confirm:13", "42"))
            .await
            .to_string()
            .contains("Ticket closed.")
    );
    let archive = route(&b, event(150, "desk:list:urgent:closed:0", staff)).await;
    assert!(archive.to_string().contains("Private problem"));
    assert!(archive.to_string().contains("desk:list:queue:open:0"));
    assert!(!archive.to_string().contains("Claim a request"));
    assert!(
        !route(&b, event(151, "desk:list:urgent:closed:0", "43"))
            .await
            .to_string()
            .contains("Private problem")
    );
    assert_eq!(
        route(&b, event(16, "desk:intake:0", staff)).await["cards"][0]["title"],
        "New tickets paused"
    );
    assert!(
        route(&c, event(17, "desk:new", "43"))
            .await
            .get("form")
            .is_none()
    );
    assert_eq!(
        route(&c, event(18, "desk:reopen:1:4", staff)).await["cards"][0]["title"],
        "Ticket not opened"
    );
    // The requester can never reopen, paused or not.
    assert!(
        !route(&c, event(181, "desk:reopen:1:4", "42"))
            .await
            .to_string()
            .contains("Ticket reopened.")
    );
    assert_eq!(
        route(&c, event(19, "desk:intake:0", staff)).await["cards"][0]["title"],
        "Refresh required"
    );
    route(&c, event(20, "desk:intake:1", staff)).await;
    let reopened = route(&c, event(21, "desk:reopen:1:4", staff)).await;
    assert!(reopened.to_string().contains("Ticket reopened."));
    assert!(
        route(&c, event(22, "desk:view:1:1", "42"))
            .await
            .to_string()
            .contains("private-marker")
    );
    assert!(
        route(&c, event(23, "desk:list:queue:open:0", staff))
            .await
            .to_string()
            .contains("Unassigned")
    );
}

#[tokio::test]
async fn native_filters_require_current_access_and_merge_the_latest_policy_once() {
    let http = MockServer::start().await;
    let app = config(Some(&http.uri()));
    let mut router = Router::new();
    let client = Client::with_origin(app.base_url, app.token).unwrap();
    automod::register(&mut router, Arc::new(app.servers.unwrap()), client).unwrap();
    let endpoint = "/api/v1/servers/10/filters";
    let initial = json!({"links":false,"words":["secret-word"],"invites":[],"unknown":42});
    let mut updated = initial.clone();
    updated["links"] = json!(true);
    let mut fresh = initial.clone();
    fresh["unknown"] = json!(57);
    let mut applied = fresh.clone();
    applied["links"] = json!(true);
    for (policy, n) in [
        (initial.clone(), 2),
        (updated, 1),
        (initial, 1),
        (fresh, 1),
        (applied.clone(), 1),
    ] {
        Mock::given(method("GET"))
            .and(path(endpoint))
            .respond_with(ResponseTemplate::new(200).set_body_json(policy))
            .up_to_n_times(n)
            .expect(n)
            .mount(&http)
            .await;
    }
    Mock::given(method("PUT"))
        .and(path(endpoint))
        .and(body_json(applied))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&http)
        .await;
    let admin = |id, name| {
        let mut e = event(id, name, "20");
        e["permissions"] = json!("2");
        e
    };
    let menu = route(&router, admin(1, "automod")).await;
    assert!(!menu.to_string().contains("secret-word"));
    assert!(!menu.to_string().contains("filters:invites"));
    route(&router, admin(2, "filters:links")).await;
    assert!(
        !route(&router, event(3, "filters:apply:2", "20"))
            .await
            .to_string()
            .contains("verified")
    );
    assert_eq!(
        route(&router, admin(4, "filters:apply:2")).await["cards"][0]["title"],
        "Refresh required"
    );
    route(&router, admin(5, "filters:links")).await;
    assert!(
        route(&router, admin(6, "filters:apply:5"))
            .await
            .to_string()
            .contains("change verified")
    );
    assert_eq!(
        route(&router, admin(7, "filters:apply:5")).await["cards"][0]["title"],
        "Refresh required"
    );
    assert_eq!(
        http.received_requests()
            .await
            .unwrap()
            .iter()
            .filter(|r| r.method.as_str() == "PUT")
            .count(),
        1
    );
}

#[tokio::test]
async fn warnings_are_personal_and_revoke_preserves_the_record() {
    let store = Store::open("sqlite::memory:").await.unwrap();
    let mut router = Router::new();
    moderation::register(
        &mut router,
        Arc::new(config(None).servers.unwrap()),
        store.pool(),
    )
    .unwrap();
    sqlx::query("INSERT INTO server_warnings(server_id,warning_id,member_id,moderator_id,reason,created_at) VALUES ('10','55','42','20','private-marker',0)")
        .execute(&store.pool()).await.unwrap();
    assert!(
        route(&router, event(1, "warnings", "42"))
            .await
            .to_string()
            .contains("private-marker")
    );
    assert!(
        !route(&router, event(2, "moderate:list:42:0", "99"))
            .await
            .to_string()
            .contains("private-marker")
    );
    assert!(
        !route(&router, event(3, "moderate:revoke:55", "42"))
            .await
            .to_string()
            .contains("private-marker")
    );
    route(&router, event(4, "moderate:revoke:55", "20")).await;
    assert!(
        route(&router, event(5, "moderate:apply:4", "20"))
            .await
            .to_string()
            .contains("Revoked")
    );
    let history = route(&router, event(6, "warnings", "42")).await.to_string();
    assert!(history.contains("private-marker") && history.contains("Revoked"));
}

#[tokio::test]
async fn instant_utilities_validate_limits_without_storage() {
    let app = config(None);
    let mut router = Router::new();
    let client = Client::with_origin(app.base_url, app.token).unwrap();
    utility::register(&mut router, None, Default::default(), client).unwrap();
    for (cmd, options, title) in [
        ("roll", json!({"sides":1}), "Invalid die"),
        ("roll", json!({"sides":10.5}), "Invalid die"),
        ("roll", json!({"sides":1000}), "D1000"),
        ("choose", json!({"options":"yes,no"}), "My pick"),
        ("choose", json!({"options":"苹果，梨"}), "My pick"),
        ("flip", json!({}), "Coin toss"),
        ("rps", json!({}), "Rock, paper, scissors"),
        ("teams", json!({"names":"A,B,C"}), "Random teams"),
        (
            "teams",
            json!({"names":"A,B,C","count":4}),
            "Check the teams",
        ),
        (
            "teams",
            json!({"names":"A,B,C","count":2.5}),
            "Check the teams",
        ),
        (
            "teams",
            json!({"names":"A,B,C","count":"bad"}),
            "Check the teams",
        ),
        ("teams", json!({"names":"A,b,B"}), "Check the teams"),
        ("teams", json!({"names":"a,@all"}), "Check the teams"),
        ("choose", json!({"options":"yes,yes"}), "Check your options"),
        (
            "choose",
            json!({"options":"@all, no"}),
            "Check your options",
        ),
    ] {
        let mut e = event(1, cmd, "42");
        e["options"] = options;
        let reply = route(&router, e).await;
        assert_eq!(reply["cards"][0]["title"], title);
    }
    let game = route(&router, event(50, "rps", "42")).await;
    let result = route(&router, click(51, &game, "Scissors")).await;
    assert_eq!(result["update"], true);
    assert_eq!(result["cards"][0]["fields"][0]["value"], "Scissors");
    let flip = route(&router, event(52, "flip", "42")).await;
    let next = route(&router, click(53, &flip, "Flip again")).await;
    assert_eq!(next["update"], true);
    assert!(matches!(
        next["cards"][0]["text"].as_str(),
        Some("Heads" | "Tails")
    ));
}

#[tokio::test]
async fn checklist_language_button_returns_to_welcome_and_switches_language() {
    let store = Store::open("sqlite::memory:").await.unwrap();
    let mut servers = config(None).servers.unwrap();
    servers.admins.public = true;
    let mut router = Router::new();
    Panel::register(&mut router, store.clone(), Arc::new(servers)).unwrap();

    let welcome = route(&router, interaction(1, "setup")).await;
    assert!(welcome.to_string().contains("English"), "{welcome}");
    let choose = route(&router, click(2, &welcome, "English")).await;
    assert!(
        choose["cards"][0]["title"]
            .as_str()
            .unwrap()
            .starts_with("What do you need?")
    );
    let back = route(&router, click(3, &choose, "Language")).await;
    assert!(back.to_string().contains("Italiano"), "{back}");
    let italian = route(&router, click(4, &back, "Italiano")).await;
    assert!(
        italian["cards"][0]["title"]
            .as_str()
            .unwrap()
            .starts_with("Cosa ti serve?"),
        "{italian}"
    );
    let saved: String =
        sqlx::query_scalar("SELECT language FROM server_language WHERE server_id='10'")
            .fetch_one(&store.pool())
            .await
            .unwrap();
    assert_eq!(saved, "it");
}
