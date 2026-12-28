use quesadilla::matador::events::{
    GatewayEvent, InteractionKind, InteractionOptionValue, parse_gateway_event,
};

#[test]
fn parses_ready_events() {
    let event = parse_gateway_event(r#"{"t":"READY","d":{"servers":[]}}"#).expect("valid event");

    assert_eq!(event, GatewayEvent::Ready);
}

#[test]
fn ignores_events_outside_the_first_increment() {
    let event =
        parse_gateway_event(r#"{"t":"MESSAGE_CREATE","d":{"id":"1"}}"#).expect("valid event");

    assert_eq!(event, GatewayEvent::Ignored);
}

#[test]
fn parses_interaction_events() {
    let event = parse_gateway_event(
        r#"{"t":"INTERACTION","d":{"id":"123","token":"token-one","kind":"chat","name":"ping"}}"#,
    )
    .expect("valid event");

    let GatewayEvent::Interaction(interaction) = event else {
        panic!("expected an interaction");
    };
    assert_eq!(interaction.id.as_str(), "123");
    assert_eq!(interaction.token.as_str(), "token-one");
    assert_eq!(interaction.kind, Some(InteractionKind::Chat));
    assert_eq!(interaction.name.as_deref(), Some("ping"));
}

#[test]
fn classifies_unknown_interaction_kinds_for_forward_compatibility() {
    let event = parse_gateway_event(
        r#"{"t":"INTERACTION","d":{"id":"123","token":"token-one","kind":"future","name":"ping"}}"#,
    )
    .expect("valid event");

    let GatewayEvent::Interaction(interaction) = event else {
        panic!("expected an interaction");
    };
    assert_eq!(interaction.kind, Some(InteractionKind::Unknown));
}

#[test]
fn rejects_interactions_without_a_token() {
    let result = parse_gateway_event(r#"{"t":"INTERACTION","d":{"id":"123","name":"ping"}}"#);

    assert!(result.is_err());
}

#[test]
fn rejects_invalid_matador_ids_in_interactions() {
    let result = parse_gateway_event(
        r#"{"t":"INTERACTION","d":{"id":"not-an-id","token":"token-one","name":"ping"}}"#,
    );

    assert!(result.is_err());
}

#[test]
fn interaction_tokens_are_redacted_in_debug_output() {
    let event = parse_gateway_event(
        r#"{"t":"INTERACTION","d":{"id":"123","token":"secret-interaction-token","kind":"chat","name":"ping"}}"#,
    )
    .expect("valid event");

    assert!(!format!("{event:?}").contains("secret-interaction-token"));
}

#[test]
// 23 lines: one normalization matrix checks each supported scalar and null absence in the same wire payload.
fn normalizes_object_options_and_ignores_null_absence() {
    let event = parse_gateway_event(
        r#"{"t":"INTERACTION","d":{"id":"123","token":"token-one","kind":"chat","name":"poll","options":{"question":"a","count":2,"yes":true,"missing":null}}}"#,
    )
    .expect("valid interaction");

    let GatewayEvent::Interaction(interaction) = event else {
        panic!("expected an interaction");
    };
    assert!(matches!(
        interaction.options.get("question"),
        Some(InteractionOptionValue::Text(text)) if text == "a"
    ));
    assert!(matches!(
        interaction.options.get("count"),
        Some(InteractionOptionValue::Number(number)) if *number == 2.0
    ));
    assert!(matches!(
        interaction.options.get("yes"),
        Some(InteractionOptionValue::Flag(true))
    ));
    assert_eq!(interaction.options.len(), 3);
}

#[test]
fn normalizes_array_options_with_name_or_id() {
    let event = parse_gateway_event(
        r#"{"t":"INTERACTION","d":{"id":"123","token":"token-one","kind":"form","name":"why","options":[{"name":"text","value":"hello"},{"id":"count","value":3}]}}"#,
    )
    .expect("valid interaction");

    let GatewayEvent::Interaction(interaction) = event else {
        panic!("expected an interaction");
    };
    assert!(matches!(
        interaction.options.get("text"),
        Some(InteractionOptionValue::Text(text)) if text == "hello"
    ));
    assert!(matches!(
        interaction.options.get("count"),
        Some(InteractionOptionValue::Number(number)) if *number == 3.0
    ));
}

#[test]
fn rejects_non_scalar_option_values_at_the_boundary() {
    let result = parse_gateway_event(
        r#"{"t":"INTERACTION","d":{"id":"123","token":"token-one","kind":"chat","name":"poll","options":{"bad":{"nested":true}}}}"#,
    );

    assert!(result.is_err());
}

#[test]
// 34 lines: one context payload exercises every supported direct or nested id source without cross-test state.
fn extracts_context_ids_from_direct_and_nested_shapes() {
    let event = parse_gateway_event(
        r#"{"t":"INTERACTION","d":{"id":"123","token":"token-one","kind":"chat","name":"ping","channel":{"id":"456"},"server_id":"789","user":{"id":"321"},"message":{"id":"654"}}}"#,
    )
    .expect("valid interaction");

    let GatewayEvent::Interaction(interaction) = event else {
        panic!("expected an interaction");
    };
    assert_eq!(
        interaction
            .context
            .channel_id
            .as_ref()
            .map(|id| id.as_str()),
        Some("456")
    );
    assert_eq!(
        interaction.context.server_id.as_ref().map(|id| id.as_str()),
        Some("789")
    );
    assert_eq!(
        interaction.context.person_id.as_ref().map(|id| id.as_str()),
        Some("321")
    );
    assert_eq!(
        interaction
            .context
            .message_id
            .as_ref()
            .map(|id| id.as_str()),
        Some("654")
    );
}

#[test]
fn malformed_optional_context_does_not_reject_the_interaction() {
    let event = parse_gateway_event(
        r#"{"t":"INTERACTION","d":{"id":"123","token":"token-one","kind":"chat","name":"ping","channel":{"unexpected":true},"server_id":false}}"#,
    )
    .expect("optional context is ignored when malformed");

    let GatewayEvent::Interaction(interaction) = event else {
        panic!("expected an interaction");
    };
    assert_eq!(interaction.context, Default::default());
}

#[test]
fn repeated_array_option_names_are_rejected_instead_of_overwritten() {
    let result = parse_gateway_event(
        r#"{"t":"INTERACTION","d":{"id":"123","token":"token-one","kind":"form","name":"why","options":[{"name":"text","value":"first"},{"name":"text","value":"second"}]}}"#,
    );

    assert!(result.is_err());
}
