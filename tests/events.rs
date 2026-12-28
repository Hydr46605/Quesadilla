use quesadilla::matador::events::{GatewayEvent, InteractionKind, parse_gateway_event};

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
    assert_eq!(interaction.kind, Some(InteractionKind::Other));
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
