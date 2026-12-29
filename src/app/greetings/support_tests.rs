use super::*;
use crate::app::{automod, moderation, tickets, utility};

fn ticket_router(store: &Store) -> Router {
    let mut router = Router::new();
    tickets::register(
        &mut router,
        Arc::new(config(None).servers.unwrap()),
        store.pool(),
    )
    .unwrap();
    router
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
        route(&c, event(18, "desk:reopen:1:4", "42")).await["cards"][0]["title"],
        "Ticket not opened"
    );
    assert_eq!(
        route(&c, event(19, "desk:intake:0", staff)).await["cards"][0]["title"],
        "Refresh required"
    );
    route(&c, event(20, "desk:intake:1", staff)).await;
    let reopened = route(&c, event(21, "desk:reopen:1:4", "42")).await;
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
}
