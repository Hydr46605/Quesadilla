use crate::app::commands::{about, ping};
use crate::matador::events::InteractionEvent;
use crate::matador::interactions::InteractionResponse;

pub fn route_interaction(interaction: &InteractionEvent) -> InteractionResponse {
    match interaction.name.as_deref() {
        Some(ping::NAME) => ping::response(),
        Some(about::NAME) => about::response(),
        _ => InteractionResponse::private_message("That command is not available."),
    }
}
