use quesadilla::app::commands;
use serde_json::json;
use torero::commands::PermissionMask;
use torero::events::{
    GatewayEvent, InteractionContextIds, InteractionEvent, InteractionKind, InteractionOptions,
    parse_gateway_event,
};
use torero::ids::MatadorId;
use torero::interactions::{InteractionToken, Reply};
use torero::{Command, Context, Router};

fn app_router() -> Router {
    commands::router(Default::default(), Default::default()).unwrap()
}

#[tokio::test(start_paused = true)]
async fn refresh_updates_the_ping_card_using_elapsed_time() {
    let router = app_router();
    let first = serde_json::to_value(answer(&router, InteractionKind::Chat, "ping").await).unwrap();
    let button = first["buttons"][0]["id"].as_str().unwrap();
    tokio::time::advance(std::time::Duration::from_secs(85)).await;
    let next =
        serde_json::to_value(answer(&router, InteractionKind::Button, button).await).unwrap();
    assert_eq!(next["update"], true);
    assert_eq!(next["cards"][0]["footer"], "Awake for 1m 25s");
    assert!(next.get("private").is_none());
    assert_eq!(next["buttons"], first["buttons"]);
}

async fn answer(router: &Router, kind: InteractionKind, name: &str) -> Reply {
    router
        .route_owned(interaction(kind, name))
        .await
        .unwrap()
        .expect("registered handler")
}

#[tokio::test]
async fn help_uses_the_registered_names_and_omits_permission_gated_commands() {
    let router = commands::router(PermissionMask::from_bits(32), Default::default()).unwrap();
    let definitions = serde_json::to_value(router.commands()).unwrap();
    let response = answer(&router, InteractionKind::Chat, "help").await;
    assert!(response.is_private());
    let help = serde_json::to_string(&response).unwrap();
    for command in definitions.as_array().unwrap() {
        let name = command["name"].as_str().unwrap();
        if name == "showcase" {
            assert_eq!(command["needs"], "32");
            assert!(!help.contains("/showcase"));
        } else if name != "help" {
            assert!(command.get("needs").is_none());
            assert!(help.contains(&format!("/{name}")));
        }
    }
    assert!(!help.contains("/posts"));
    assert!(!help.contains("/updates"));
}

#[tokio::test]
async fn help_shortcuts_round_trip_privately_without_public_ping_or_colors() {
    let router = app_router();
    let wire = serde_json::to_value(answer(&router, InteractionKind::Chat, "help").await).unwrap();
    assert_eq!(wire["private"], true);
    let buttons = wire["buttons"].as_array().unwrap();
    assert_eq!(buttons.len(), 2);
    assert!(wire.get("content").is_none());
    assert!(wire["cards"][0].get("picture").is_none());
    assert!(wire["cards"][0].get("color").is_none());
    for button in buttons {
        let name = button["id"].as_str().unwrap();
        let reply = answer(&router, InteractionKind::Button, name).await;
        let update = serde_json::to_value(reply).unwrap();
        assert_eq!(update["update"], true);
        assert_eq!(update["private"], true);
        assert!(update["cards"][0].get("color").is_none());
        let controls = update["buttons"].as_array().unwrap();
        let back = controls.last().unwrap()["id"].as_str().unwrap();
        let home =
            serde_json::to_value(answer(&router, InteractionKind::Button, back).await).unwrap();
        assert_eq!(home["private"], true);
        assert_eq!(home["update"], true);
        assert_eq!(home["cards"], wire["cards"]);
        assert_eq!(home["buttons"], wire["buttons"]);
    }
}

#[tokio::test]
async fn showcase_never_rebroadcasts_mentions_or_form_input() {
    let router = commands::router(PermissionMask::from_bits(32), Default::default()).unwrap();
    for payload in [
        r#"{"kind":"chat","name":"showcase","options":{"topic":"<@123>"}}"#,
        r#"{"kind":"menu","name":"showcase:menu","values":["<@123>"]}"#,
        r#"{"kind":"form","name":"showcase-feedback","options":{"impression":"<@123>"}}"#,
    ] {
        let mut event: serde_json::Value = serde_json::from_str(payload).unwrap();
        event["id"] = json!("1");
        event["token"] = json!("fixture");
        let response = router
            .route_owned(serde_json::from_value(event).unwrap())
            .await
            .unwrap()
            .unwrap();
        assert!(!serde_json::to_string(&response).unwrap().contains("<@123>"));
    }
}

#[tokio::test]
async fn application_router_keeps_ping_and_about_available() {
    let router = app_router();
    let ping = answer(&router, InteractionKind::Chat, "ping").await;
    let about = answer(&router, InteractionKind::Chat, "about").await;

    assert_eq!(
        serde_json::to_value(ping).unwrap()["cards"][0]["title"],
        "Pong! Right on time."
    );
    assert!(
        serde_json::to_string(&about)
            .unwrap()
            .contains(env!("CARGO_PKG_VERSION"))
    );
    for name in ["unknown", "ping:other", "showcase"] {
        assert!(
            router
                .route(&interaction(InteractionKind::Chat, name))
                .await
                .unwrap()
                .is_none()
        );
    }
}

#[tokio::test]
async fn showcase_response_contains_native_card_button_and_menu() {
    let router = commands::router(PermissionMask::from_bits(32), Default::default()).unwrap();
    let response = answer(&router, InteractionKind::Chat, "showcase").await;

    response.validate().expect("valid showcase response");
    let wire = serde_json::to_value(response).expect("showcase serializes");
    assert_eq!(wire["cards"].as_array().map(Vec::len), Some(1));
    assert_eq!(wire["buttons"].as_array().map(Vec::len), Some(3));
    assert_eq!(wire["menus"].as_array().map(Vec::len), Some(1));
    assert!(wire["cards"][0].get("color").is_none());
}

#[tokio::test]
async fn showcase_update_form_menu_and_suggestion_routes_work() {
    let router = commands::router(PermissionMask::from_bits(32), Default::default()).unwrap();
    let update = answer(
        &router,
        InteractionKind::Button,
        commands::showcase::UPDATE_BUTTON,
    )
    .await;
    let form = answer(
        &router,
        InteractionKind::Button,
        commands::showcase::FORM_BUTTON,
    )
    .await;
    let suggest = answer(&router, InteractionKind::Suggest, "showcase").await;

    assert_eq!(serde_json::to_value(update).unwrap()["update"], json!(true));
    assert!(serde_json::to_value(form).unwrap()["form"].is_object());
    assert!(serde_json::to_value(suggest).unwrap()["choices"].is_array());

    let mut menu = interaction(InteractionKind::Menu, commands::showcase::MENU);
    menu.values = vec!["cards".to_owned()];
    let menu_response = router.route(&menu).await.unwrap().unwrap();
    assert_eq!(
        serde_json::to_value(menu_response).unwrap()["cards"][0]["text"],
        "You picked: cards."
    );
}

#[tokio::test]
async fn component_prefix_routes_receive_the_argument_after_the_colon() {
    let mut router = Router::new();
    router
        .button("vote", |context| async move {
            let argument = context.component_argument().unwrap_or("missing");
            Ok(Reply::public_message(format!("argument: {argument}")))
        })
        .unwrap();

    let response = answer(&router, InteractionKind::Button, "vote:yes").await;

    assert_eq!(response.content(), Some("argument: yes"));
}

#[tokio::test]
async fn exact_component_routes_win_over_prefix_routes() {
    let mut router = Router::new();
    router
        .button("vote", |_| async { Ok(Reply::public_message("prefix")) })
        .unwrap();
    router
        .button("vote:no", |_| async { Ok(Reply::public_message("exact")) })
        .unwrap();

    let response = answer(&router, InteractionKind::Button, "vote:no").await;

    assert_eq!(response.content(), Some("exact"));
}

#[tokio::test]
async fn message_and_person_commands_with_the_same_name_are_distinct() {
    let mut router = Router::new();
    router
        .command(Command::message("inspect", "Read message"), |_| async {
            Ok(Reply::private_message("message"))
        })
        .unwrap();
    router
        .command(Command::person("inspect", "Read profile"), |_| async {
            Ok(Reply::private_message("person"))
        })
        .unwrap();
    let message = answer(&router, InteractionKind::Message, "inspect").await;
    let person = answer(&router, InteractionKind::Person, "inspect").await;
    assert_eq!(message.content(), Some("message"));
    assert_eq!(person.content(), Some("person"));
}

#[test]
// 23 lines: one parsed interaction exercises every typed accessor against the same normalized boundary input.
fn typed_context_accessors_read_normalized_options() {
    let interaction = parsed_interaction(
        r#"{"t":"INTERACTION","d":{"id":"123","token":"token-one","kind":"form","name":"feedback","options":{"text":"hello","count":2,"yes":true,"role":"456"},"values":["north"],"channel_id":"789"}}"#,
    );
    let context = Context::new(interaction);

    assert_eq!(context.text_option("text"), Some("hello"));
    assert_eq!(context.number_option("count"), Some(2.0));
    assert_eq!(context.flag_option("yes"), Some(true));
    assert_eq!(
        context
            .matador_id_option("role")
            .expect("valid role id")
            .map(|id| id.as_str().to_owned()),
        Some("456".to_owned())
    );
    assert_eq!(context.values(), &["north".to_owned()]);
    assert_eq!(
        context.ids().channel_id.as_ref().map(|id| id.as_str()),
        Some("789")
    );
    assert!(context.is_component());
}

#[test]
fn invalid_id_options_are_reported_instead_of_being_coerced() {
    let interaction = parsed_interaction(
        r#"{"t":"INTERACTION","d":{"id":"123","token":"token-one","kind":"chat","name":"x","options":{"role":"not-an-id"}}}"#,
    );
    let context = Context::new(interaction);

    assert!(context.matador_id_option("role").is_err());
}

#[test]
fn component_argument_is_none_without_a_nonempty_colon_argument() {
    let interaction = interaction(InteractionKind::Button, "vote");
    let context = Context::new(interaction);

    assert_eq!(context.component_argument(), None);
    assert!(context.is_component());
    assert!(!context.is_command());
    assert!(!context.is_suggestion());
}

fn interaction(kind: InteractionKind, name: &str) -> InteractionEvent {
    InteractionEvent {
        id: matador_id("123"),
        token: InteractionToken::parse("interaction-token").expect("valid token"),
        kind: Some(kind),
        name: Some(name.to_owned()),
        options: InteractionOptions::default(),
        values: Vec::new(),
        context: InteractionContextIds::default(),
    }
}

fn parsed_interaction(text: &str) -> InteractionEvent {
    let GatewayEvent::Interaction(interaction) =
        parse_gateway_event(text).expect("valid interaction")
    else {
        panic!("expected an interaction");
    };
    *interaction
}

fn matador_id(value: &str) -> MatadorId {
    MatadorId::parse(value).expect("valid id")
}
