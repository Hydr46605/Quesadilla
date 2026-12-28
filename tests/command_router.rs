use quesadilla::app::command_router::route_interaction;
use quesadilla::matador::events::{InteractionEvent, InteractionKind};
use quesadilla::matador::ids::MatadorId;
use quesadilla::matador::interactions::InteractionToken;

#[test]
fn ping_answers_publicly() {
    let response = route_interaction(&interaction(Some("ping")));

    assert_eq!(response.content, "Pong.");
    assert!(!response.private);
}

#[test]
fn about_names_the_application_and_version() {
    let response = route_interaction(&interaction(Some("about")));

    assert!(response.content.starts_with("Quesadilla "));
    assert!(response.content.contains("Rust application bot"));
    assert!(!response.private);
}

#[test]
fn unknown_commands_answer_privately() {
    let response = route_interaction(&interaction(Some("unknown")));

    assert_eq!(response.content, "That command is not available.");
    assert!(response.private);
}

#[test]
fn missing_command_name_answers_privately() {
    let response = route_interaction(&interaction(None));

    assert_eq!(response.content, "That command is not available.");
    assert!(response.private);
}

fn interaction(name: Option<&str>) -> InteractionEvent {
    InteractionEvent {
        id: MatadorId::parse("123").expect("valid id"),
        token: InteractionToken::parse("interaction-token").expect("valid token"),
        kind: Some(InteractionKind::Chat),
        name: name.map(str::to_owned),
    }
}
