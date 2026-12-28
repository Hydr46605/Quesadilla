use serde::Serialize;

use crate::error::Result;
use crate::matador::components::{
    Button, Card, MAX_BUTTONS, MAX_CARDS, MAX_MENUS, Menu, validate_cards, validate_component_count,
};

#[must_use]
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct MessagePayload {
    #[serde(skip_serializing_if = "Option::is_none")]
    content: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    previews: Option<bool>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    cards: Vec<Card>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    buttons: Vec<Button>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    menus: Vec<Menu>,
}

impl MessagePayload {
    pub fn new(content: impl Into<String>) -> Self {
        Self::default().with_content(content)
    }

    pub fn with_content(mut self, content: impl Into<String>) -> Self {
        self.content = Some(content.into());
        self
    }

    /// On PATCH, `false` removes existing automatic link previews.
    pub fn without_previews(mut self) -> Self {
        self.previews = Some(false);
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

    pub fn validate(&self) -> Result<()> {
        validate_component_count("cards", self.cards.len(), MAX_CARDS)?;
        validate_component_count("buttons", self.buttons.len(), MAX_BUTTONS)?;
        validate_component_count("menus", self.menus.len(), MAX_MENUS)?;
        validate_cards(&self.cards)
    }
}
