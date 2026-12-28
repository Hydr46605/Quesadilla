use serde::Serialize;

use crate::error::{QuesadillaError, Result};
use crate::matador::components::{Button, Card, Form, Menu};

const MAX_CARDS: usize = 10;
const MAX_BUTTONS: usize = 25;
const MAX_MENUS: usize = 5;

// Cohesive wire builder: its methods compose one response object, and validation stays centralized.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct InteractionResponse {
    #[serde(skip_serializing_if = "Option::is_none")]
    content: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    cards: Vec<Card>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    buttons: Vec<Button>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    menus: Vec<Menu>,
    #[serde(skip_serializing_if = "is_false")]
    private: bool,
    #[serde(skip_serializing_if = "is_false")]
    wait: bool,
    #[serde(skip_serializing_if = "is_false")]
    update: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    form: Option<Form>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    choices: Vec<String>,
}

impl InteractionResponse {
    pub fn public_message(content: impl Into<String>) -> Self {
        Self::default().with_content(content)
    }

    pub fn private_message(content: impl Into<String>) -> Self {
        Self::public_message(content).private()
    }

    pub fn working() -> Self {
        Self::default().wait()
    }

    pub fn suggestions<Choice>(choices: impl IntoIterator<Item = Choice>) -> Self
    where
        Choice: Into<String>,
    {
        Self {
            choices: choices.into_iter().map(Into::into).collect(),
            ..Self::default()
        }
    }

    pub fn with_content(mut self, content: impl Into<String>) -> Self {
        self.content = Some(content.into());
        self
    }

    pub fn with_card(mut self, card: Card) -> Self {
        self.cards.push(card);
        self
    }

    pub fn with_button(mut self, button: Button) -> Self {
        self.buttons.push(button);
        self
    }

    pub fn with_menu(mut self, menu: Menu) -> Self {
        self.menus.push(menu);
        self
    }

    pub fn with_form(mut self, form: Form) -> Self {
        self.form = Some(form);
        self
    }

    pub fn private(mut self) -> Self {
        self.private = true;
        self
    }

    pub fn wait(mut self) -> Self {
        self.wait = true;
        self
    }

    pub fn update(mut self) -> Self {
        self.update = true;
        self
    }

    pub fn content(&self) -> Option<&str> {
        self.content.as_deref()
    }

    pub fn is_private(&self) -> bool {
        self.private
    }

    pub fn validate(&self) -> Result<()> {
        validate_count("cards", self.cards.len(), MAX_CARDS)?;
        validate_count("buttons", self.buttons.len(), MAX_BUTTONS)?;
        validate_count("menus", self.menus.len(), MAX_MENUS)?;
        validate_cards(&self.cards)
    }
}

fn validate_count(component: &'static str, count: usize, limit: usize) -> Result<()> {
    if count > limit {
        return Err(QuesadillaError::InteractionComponentLimit {
            component,
            count,
            limit,
        });
    }
    Ok(())
}

fn validate_cards(cards: &[Card]) -> Result<()> {
    for card in cards {
        card.validate()?;
    }
    Ok(())
}

fn is_false(value: &bool) -> bool {
    !*value
}
