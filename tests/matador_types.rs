use quesadilla::matador::ids::MatadorId;
use quesadilla::matador::interactions::InteractionToken;
use quesadilla::matador::token::BotToken;

#[test]
fn matador_ids_accept_the_u64_ceiling() {
    let id = MatadorId::parse("18446744073709551615").expect("maximum u64 id");

    assert_eq!(id.as_str(), "18446744073709551615");
}

#[test]
fn matador_ids_reject_values_beyond_u64() {
    assert!(MatadorId::parse("18446744073709551616").is_err());
}

#[test]
fn matador_ids_reject_signs_and_empty_values() {
    assert!(MatadorId::parse("+123").is_err());
    assert!(MatadorId::parse("").is_err());
}

#[test]
fn bot_tokens_are_redacted_in_debug_output() {
    let token = BotToken::parse("secret-bot-token").expect("valid token");

    assert_eq!(format!("{token:?}"), "BotToken(<redacted>)");
}

#[test]
fn interaction_tokens_reject_control_characters() {
    assert!(InteractionToken::parse("first\nsecond").is_err());
}

#[test]
fn bot_tokens_reject_edge_whitespace() {
    assert!(BotToken::parse(" secret-bot-token").is_err());
    assert!(BotToken::parse("secret-bot-token ").is_err());
}

#[test]
fn invalid_matador_id_errors_do_not_echo_untrusted_input() {
    let error = MatadorId::parse("12\n34").expect_err("invalid id rejected");

    assert!(!format!("{error}").contains("12\n34"));
}
