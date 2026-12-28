use crate::app::interaction_context::InteractionContext;
use crate::matador::commands::{CommandDefinition, CommandOption};
use crate::matador::components::{Button, Card, ComponentId, Form, FormField, Menu, MenuChoice};
use crate::matador::interactions::InteractionResponse;

pub const NAME: &str = "showcase";
pub const UPDATE_BUTTON: &str = "showcase:update";
pub const FORM_BUTTON: &str = "showcase:form";
pub const MENU: &str = "showcase:menu";
pub const FORM: &str = "showcase-feedback";

pub fn definition() -> CommandDefinition {
    CommandDefinition::chat(NAME, "Show native Matador interaction components").with_option(
        CommandOption::text("topic")
            .about("A topic to highlight")
            .suggested(),
    )
}

pub fn response(context: &InteractionContext) -> InteractionResponse {
    let topic = context.text_option("topic").unwrap_or("native components");
    InteractionResponse::public_message("Matador native component showcase.")
        .with_card(showcase_card(topic))
        .with_button(action_button(UPDATE_BUTTON, "Update this card"))
        .with_button(action_button(FORM_BUTTON, "Open a form"))
        .with_button(link_button())
        .with_menu(showcase_menu())
}

pub fn update_response() -> InteractionResponse {
    InteractionResponse::public_message("The showcase was updated in place.")
        .update()
        .with_card(
            Card::new()
                .title("Showcase updated")
                .text("This card replaced the message that owned the button.")
                .color("#38d0e0")
                .expect("valid showcase color")
                .field("Mechanism", "update: true"),
        )
}

pub fn form_response() -> InteractionResponse {
    InteractionResponse::default().with_form(showcase_form())
}

pub fn menu_response(context: &InteractionContext) -> InteractionResponse {
    let selected = context.values().join(", ");
    InteractionResponse::private_message(format!("You picked: {selected}."))
}

pub fn feedback_response(context: &InteractionContext) -> InteractionResponse {
    let feedback = context.text_option("impression").unwrap_or("nothing yet");
    InteractionResponse::private_message(format!("Feedback received: {feedback}"))
}

pub fn suggestions() -> InteractionResponse {
    InteractionResponse::suggestions(["matador", "components", "cards", "rust"])
}

fn showcase_card(topic: &str) -> Card {
    Card::new()
        .title("Native interaction card")
        .text(format!("Topic: {topic}"))
        .color("#fc2673")
        .expect("valid showcase color")
        .field("Primitive", "card")
        .field("Buttons", "action and link")
        .footer("Quesadilla scaffold")
}

fn action_button(id: &str, label: &str) -> Button {
    Button::main_action(component_id(id), label).expect("valid showcase button")
}

fn link_button() -> Button {
    Button::link("Matador", "https://matador.chat").expect("valid showcase link")
}

fn showcase_menu() -> Menu {
    Menu::new(
        component_id(MENU),
        Some("Pick a primitive".to_owned()),
        vec![
            MenuChoice::new("cards", "Cards").expect("valid menu choice"),
            MenuChoice::new("buttons", "Buttons").expect("valid menu choice"),
            MenuChoice::new("forms", "Forms").expect("valid menu choice"),
        ],
    )
    .expect("valid showcase menu")
}

fn showcase_form() -> Form {
    Form::new(
        component_id(FORM),
        "Component feedback",
        vec![
            FormField::new(component_id("impression"), "What do you think?", true)
                .expect("valid form field"),
        ],
    )
    .expect("valid showcase form")
}

fn component_id(value: &str) -> ComponentId {
    ComponentId::parse(value).expect("valid showcase component id")
}
