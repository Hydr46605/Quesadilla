use quesadilla::app::commands;
use quesadilla::app::interaction_context::InteractionContext;
use quesadilla::app::interaction_router::InteractionRouter;
use quesadilla::matador::events::{
    GatewayEvent, InteractionContextIds, InteractionEvent, InteractionKind, InteractionOptions,
    parse_gateway_event,
};
use quesadilla::matador::ids::MatadorId;
use quesadilla::matador::interactions::{InteractionResponse, InteractionToken};
use serde_json::json;

#[tokio::test]
// 25 lines: the regression scenario compares two existing commands and the unknown-command fallback together.
async fn application_router_keeps_ping_and_about_available() {
    let router = commands::interaction_router();

    let ping = router
        .route(&interaction(InteractionKind::Chat, "ping"))
        .await;
    let about = router
        .route(&interaction(InteractionKind::Chat, "about"))
        .await;
    let unknown = router
        .route(&interaction(InteractionKind::Chat, "unknown"))
        .await;

    assert_eq!(ping.content(), Some("Pong."));
    assert!(
        about
            .content()
            .is_some_and(|text| text.starts_with("Quesadilla "))
    );
    assert_eq!(
        unknown.content(),
        Some("That interaction is not available.")
    );
    assert!(unknown.is_private());
}

#[tokio::test]
async fn showcase_response_contains_native_card_button_and_menu() {
    let router = commands::interaction_router();
    let response = router
        .route(&interaction(InteractionKind::Chat, "showcase"))
        .await;

    response.validate().expect("valid showcase response");
    let wire = serde_json::to_value(response).expect("showcase serializes");
    assert_eq!(wire["cards"].as_array().map(Vec::len), Some(1));
    assert_eq!(wire["buttons"].as_array().map(Vec::len), Some(3));
    assert_eq!(wire["menus"].as_array().map(Vec::len), Some(1));
    assert_eq!(wire["cards"][0]["color"], json!("#fc2673"));
}

#[tokio::test]
// 28 lines: the showcase contract is one component graph spanning update, form, menu, and suggestion routes.
async fn showcase_update_form_menu_and_suggestion_routes_work() {
    let router = commands::interaction_router();

    let update = router
        .route(&interaction(
            InteractionKind::Button,
            commands::showcase::UPDATE_BUTTON,
        ))
        .await;
    let form = router
        .route(&interaction(
            InteractionKind::Button,
            commands::showcase::FORM_BUTTON,
        ))
        .await;
    let suggest = router
        .route(&interaction(InteractionKind::Suggest, "showcase"))
        .await;

    assert_eq!(serde_json::to_value(update).unwrap()["update"], json!(true));
    assert!(serde_json::to_value(form).unwrap()["form"].is_object());
    assert!(serde_json::to_value(suggest).unwrap()["choices"].is_array());

    let mut menu = interaction(InteractionKind::Menu, commands::showcase::MENU);
    menu.values = vec!["cards".to_owned()];
    let menu_response = router.route(&menu).await;
    assert_eq!(menu_response.content(), Some("You picked: cards."));
}

#[tokio::test]
async fn component_prefix_routes_receive_the_argument_after_the_colon() {
    let mut router = InteractionRouter::new();
    router.button("vote", |context| async move {
        let argument = context.component_argument().unwrap_or("missing");
        InteractionResponse::public_message(format!("argument: {argument}"))
    });

    let response = router
        .route(&interaction(InteractionKind::Button, "vote:yes"))
        .await;

    assert_eq!(response.content(), Some("argument: yes"));
}

#[tokio::test]
async fn exact_component_routes_win_over_prefix_routes() {
    let mut router = InteractionRouter::new();
    router.button("vote", |_| async {
        InteractionResponse::public_message("prefix")
    });
    router.button("vote:no", |_| async {
        InteractionResponse::public_message("exact")
    });

    let response = router
        .route(&interaction(InteractionKind::Button, "vote:no"))
        .await;

    assert_eq!(response.content(), Some("exact"));
}

#[tokio::test]
async fn message_and_person_kinds_use_command_handlers() {
    let mut router = InteractionRouter::new();
    router.command("inspect", |_| async {
        InteractionResponse::public_message("inspected")
    });

    let message = router
        .route(&interaction(InteractionKind::Message, "inspect"))
        .await;
    let person = router
        .route(&interaction(InteractionKind::Person, "inspect"))
        .await;

    assert_eq!(message.content(), Some("inspected"));
    assert_eq!(person.content(), Some("inspected"));
}

#[test]
// 23 lines: one parsed interaction exercises every typed accessor against the same normalized boundary input.
fn typed_context_accessors_read_normalized_options() {
    let interaction = parsed_interaction(
        r#"{"t":"INTERACTION","d":{"id":"123","token":"token-one","kind":"form","name":"feedback","options":{"text":"hello","count":2,"yes":true,"role":"456"},"values":["north"],"channel_id":"789"}}"#,
    );
    let context = InteractionContext::new(interaction);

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
    let context = InteractionContext::new(interaction);

    assert!(context.matador_id_option("role").is_err());
}

#[test]
fn component_argument_is_none_without_a_nonempty_colon_argument() {
    let interaction = interaction(InteractionKind::Button, "vote");
    let context = InteractionContext::new(interaction);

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
