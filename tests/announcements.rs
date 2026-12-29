use std::time::Duration;

use quesadilla::app::commands::{self, Announcers};
use serde_json::{Value, json};
use torero::Router;
use torero::events::{GatewayEvent, parse_gateway_event};

fn router() -> Router {
    let publishers = Announcers::parse("10:20,11:20").unwrap();
    commands::router(Default::default(), publishers).unwrap()
}

fn event(id: &str, kind: &str, name: &str) -> Value {
    json!({
        "id": id, "kind": kind, "name": name, "token": "fixture",
        "server_id":"10", "person_id":"20", "channel_id":"30"
    })
}

async fn dispatch(router: &Router, payload: Value) -> Option<Value> {
    let frame = json!({"t":"INTERACTION","d":payload});
    let GatewayEvent::Interaction(interaction) = parse_gateway_event(&frame.to_string()).unwrap()
    else {
        panic!("expected an interaction")
    };
    let reply = router.route_owned(*interaction).await.unwrap()?;
    Some(serde_json::to_value(reply).unwrap())
}

async fn route(router: &Router, payload: Value) -> Value {
    dispatch(router, payload).await.expect("registered route")
}

async fn draft(router: &Router) -> Value {
    let editor = route(router, event("100", "chat", "announce")).await;
    let form = &editor["form"];
    assert_eq!(form["fields"][0]["id"], "title");
    assert_eq!(form["fields"][1]["id"], "body");
    let mut submission = event("101", "form", form["id"].as_str().unwrap());
    submission["options"] = json!({"title":"Library hours","body":"Open until 8 pm."});
    submission
}

async fn preview(router: &Router) -> Value {
    let reply = route(router, draft(router).await).await;
    assert_eq!(reply["private"], true);
    assert_eq!(reply["previews"], false);
    assert_eq!(reply["cards"][0]["title"], "Library hours");
    assert_eq!(reply["cards"][0]["text"], "Open until 8 pm.");
    reply
}

fn click(preview: &Value, index: usize) -> Value {
    event(
        "102",
        "button",
        preview["buttons"][index]["id"].as_str().unwrap(),
    )
}

fn assert_denied(reply: &Value) {
    assert_eq!(reply["private"], true);
    assert_eq!(reply["cards"].as_array().unwrap().len(), 1);
    assert!(reply["cards"][0].get("color").is_none());
    for field in ["form", "buttons", "update"] {
        assert!(reply.get(field).is_none());
    }
    assert!(!reply.to_string().contains("Library hours"));
}

#[tokio::test]
async fn announcement_image_is_private_until_its_own_preview_is_confirmed() {
    let router = router();
    let first = preview(&router).await;
    let form = route(&router, click(&first, 2)).await;
    let mut image = event("103", "form", form["form"]["id"].as_str().unwrap());
    image["options"] = json!({"picture":"https://matador.chat/api/v1/media/library"});
    let mut wrong = image.clone();
    wrong["channel_id"] = json!("99");
    assert_denied(&route(&router, wrong).await);
    let illustrated = route(&router, image.clone()).await;
    assert_eq!(illustrated["private"], true);
    assert_eq!(illustrated["cards"][0]["picture"], "u-library");
    assert_denied(&route(&router, image).await);
    assert_denied(&route(&router, click(&first, 0)).await);
    let public = route(&router, click(&illustrated, 0)).await;
    assert_eq!(public["cards"], illustrated["cards"]);
    assert!(public.get("private").is_none());
    assert_denied(&route(&router, click(&illustrated, 0)).await);
}

#[tokio::test]
async fn help_only_offers_a_draft_to_the_current_publisher_and_rechecks_on_click() {
    let router = router();
    let help = route(&router, event("1", "command", "help")).await;
    let open = help["buttons"]
        .as_array()
        .unwrap()
        .iter()
        .find(|b| b["label"] == "Draft notice")
        .unwrap()["id"]
        .as_str()
        .unwrap();
    assert!(route(&router, event("2", "button", open)).await["form"].is_object());
    for (field, value) in [
        ("person_id", json!("21")),
        ("channel_id", Value::Null),
        ("server_id", json!("90")),
        ("user", json!("44")),
    ] {
        let mut other = event("3", "command", "help");
        other[field] = value;
        let member = route(&router, other.clone()).await;
        assert!(!member.to_string().contains("/announce"));
        assert!(!member.to_string().contains(open));
        other["kind"] = json!("button");
        other["name"] = json!(open);
        assert_denied(&route(&router, other).await);
    }
}

#[test]
fn malformed_or_oversized_publisher_lists_fail_closed() {
    for bad in [
        "",
        "12",
        "1:",
        ":2",
        " 1:2",
        "1:2,",
        "1:2:3",
        "1:2,1:3",
        "1:18446744073709551616",
    ] {
        assert!(Announcers::parse(bad).is_err());
    }
    let large = (1..=129)
        .map(|n| format!("{n}:2"))
        .collect::<Vec<_>>()
        .join(",");
    assert!(Announcers::parse(&large).is_err());
}

#[tokio::test]
async fn disabled_unauthorized_and_ambiguous_commands_never_open_a_form() {
    let command = event("100", "chat", "announce");
    let disabled = commands::router(Default::default(), Default::default()).unwrap();
    assert!(dispatch(&disabled, command.clone()).await.is_none());
    let router = router();
    for kind in ["person", "message", "button"] {
        assert!(
            dispatch(&router, event("100", kind, "announce"))
                .await
                .is_none()
        );
    }
    for (field, value) in [
        ("person_id", json!("21")),
        ("user", json!({"id":"21"})),
        ("user_id", json!(false)),
        ("person_id", Value::Null),
        ("server_id", Value::Null),
        ("channel_id", Value::Null),
        ("server", json!("11")),
        ("channel", json!("31")),
    ] {
        let mut changed = command.clone();
        changed[field] = value;
        assert_denied(&route(&router, changed).await);
    }
}

#[tokio::test]
async fn a_draft_is_bound_to_the_author_server_channel_and_current_step() {
    let router = router();
    let submission = draft(&router).await;
    for (field, value) in [
        ("person_id", "21"),
        ("server_id", "11"),
        ("channel_id", "31"),
        ("name", "announce-draft:99"),
    ] {
        let mut other = submission.clone();
        other[field] = json!(value);
        assert_denied(&route(&router, other).await);
    }
    let card = route(&router, submission.clone()).await;
    assert_denied(&route(&router, submission).await);
    for kind in ["chat", "form", "message"] {
        let mut wrong_kind = click(&card, 0);
        wrong_kind["kind"] = json!(kind);
        assert!(dispatch(&router, wrong_kind).await.is_none());
    }
    for (field, value) in [
        ("person_id", "21"),
        ("server_id", "11"),
        ("channel_id", "31"),
        ("name", "announce-post:100"),
    ] {
        let mut other = click(&card, 0);
        other[field] = json!(value);
        assert_denied(&route(&router, other).await);
    }
    assert_eq!(
        route(&router, click(&card, 0)).await["cards"],
        card["cards"]
    );
}

#[tokio::test]
async fn two_clicks_return_exactly_one_public_copy_of_the_preview() {
    let router = router();
    let card = preview(&router).await;
    let mut second = click(&card, 0);
    second["id"] = json!("103");
    let (a, b) = tokio::join!(route(&router, click(&card, 0)), route(&router, second));
    let (posted, denied) = if a["private"] == true { (b, a) } else { (a, b) };
    assert_eq!(
        posted,
        json!({"content":"Announcement","cards":card["cards"],"previews":false})
    );
    assert_denied(&denied);
}

#[tokio::test(start_paused = true)]
async fn expired_replaced_and_discarded_drafts_cannot_be_posted() {
    let router = router();
    let submission = draft(&router).await;
    tokio::time::advance(Duration::from_secs(300)).await;
    assert_denied(&route(&router, submission).await);
    let expired = preview(&router).await;
    tokio::time::advance(Duration::from_secs(300)).await;
    assert_denied(&route(&router, click(&expired, 0)).await);
    let replaced = preview(&router).await;
    route(&router, event("120", "chat", "announce")).await;
    assert_denied(&route(&router, click(&replaced, 0)).await);
    let discarded = preview(&router).await;
    let cancel = route(&router, click(&discarded, 1)).await;
    assert_eq!(cancel["private"], true);
    assert_eq!(cancel["update"], true);
    assert_denied(&route(&router, click(&discarded, 0)).await);
}

#[tokio::test]
async fn rejects_blank_oversized_or_notifying_text_without_echoing_it() {
    let router = router();
    for options in [
        json!({"title":" ","body":"Hello"}),
        json!({"title":"Notice","body":true}),
        json!({"title":"a\nb","body":"Hello"}),
        json!({"title":"a".repeat(81),"body":"Hello"}),
        json!({"title":"Notice","body":"b".repeat(1001)}),
        json!({"title":"<@21>","body":"Hello"}),
        json!({"title":"Notice","body":"<@&42>"}),
    ] {
        let mut form = draft(&router).await;
        form["options"] = options;
        let reply = route(&router, form).await;
        assert_denied(&reply);
        assert!(!reply.to_string().contains("<@"));
    }
}
