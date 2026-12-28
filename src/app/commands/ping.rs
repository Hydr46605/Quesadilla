use crate::matador::commands::CommandDefinition;
use crate::matador::interactions::InteractionResponse;

pub const NAME: &str = "ping";

pub fn definition() -> CommandDefinition {
    CommandDefinition::chat(NAME, "Check whether Quesadilla is answering")
}

pub fn response() -> InteractionResponse {
    InteractionResponse::public_message("Pong.")
}
