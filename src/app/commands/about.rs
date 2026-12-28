use crate::app::interaction_context::InteractionContext;
use crate::matador::commands::CommandDefinition;
use crate::matador::components::{Button, ButtonColor, Card, ComponentId};
use crate::matador::interactions::InteractionResponse;

pub const NAME: &str = "about";
pub(super) const STYLE_BUTTON: &str = "about-style";

pub fn definition() -> CommandDefinition {
    CommandDefinition::chat(
        NAME,
        "Open a private Quesadilla card and try different colors",
    )
}

pub fn response() -> InteractionResponse {
    about_card("#fc2673")
}

pub(super) fn change_style(context: &InteractionContext) -> InteractionResponse {
    let color = match context.component_argument() {
        Some("chili") => "#c93625",
        Some("lime") => "#27834a",
        Some("blue") => "#2964be",
        _ => return InteractionResponse::private_message("That card color is unavailable."),
    };
    about_card(color).update()
}

fn about_card(color: &str) -> InteractionResponse {
    let card = Card::new()
        .title("Quesadilla for Matador")
        .text("Try /ping to check the connection or /help to see commands.")
        .footer("Color changes apply only to this card.")
        .color(color)
        .expect("built-in theme colors use six hex digits");
    InteractionResponse::private_message(concat!("Quesadilla ", env!("CARGO_PKG_VERSION")))
        .with_card(card)
        .with_button(style_button("chili", "Chili", ButtonColor::Red))
        .with_button(style_button("lime", "Lime", ButtonColor::Green))
        .with_button(style_button("blue", "Blue corn", ButtonColor::Blue))
}

fn style_button(key: &str, label: &str, color: ButtonColor) -> Button {
    let id = ComponentId::parse(&format!("{STYLE_BUTTON}:{key}")).expect("static style key");
    Button::colored_action(id, label, color).expect("static theme label")
}
