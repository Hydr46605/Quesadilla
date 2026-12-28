use crate::matador::commands::CommandDefinition;
use crate::matador::interactions::InteractionResponse;

pub const NAME: &str = "about";

pub fn definition() -> CommandDefinition {
    CommandDefinition::chat(NAME, "Show what Quesadilla is")
}

pub fn response() -> InteractionResponse {
    InteractionResponse::public_message(format!(
        "Quesadilla {} — a Rust application bot for Matador.",
        env!("CARGO_PKG_VERSION")
    ))
}
