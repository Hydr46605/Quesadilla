use serde::Serialize;

use crate::error::Result;
use crate::matador::components::{ComponentId, LinkUrl, validate_label};

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(untagged)]
pub enum Button {
    Action(ActionButton),
    Link(LinkButton),
}

impl Button {
    pub fn action(id: ComponentId, label: impl Into<String>) -> Result<Self> {
        Ok(Self::Action(ActionButton::new(id, label, false)?))
    }

    pub fn main_action(id: ComponentId, label: impl Into<String>) -> Result<Self> {
        Ok(Self::Action(ActionButton::new(id, label, true)?))
    }

    pub fn link(label: impl Into<String>, url: &str) -> Result<Self> {
        Ok(Self::Link(LinkButton::new(label, url)?))
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ActionButton {
    id: ComponentId,
    label: String,
    #[serde(skip_serializing_if = "is_false")]
    main: bool,
}

impl ActionButton {
    fn new(id: ComponentId, label: impl Into<String>, main: bool) -> Result<Self> {
        let label = label.into();
        validate_label(&label)?;
        Ok(Self { id, label, main })
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct LinkButton {
    label: String,
    url: LinkUrl,
}

impl LinkButton {
    fn new(label: impl Into<String>, url: &str) -> Result<Self> {
        let label = label.into();
        validate_label(&label)?;
        Ok(Self {
            label,
            url: LinkUrl::parse(url)?,
        })
    }
}

fn is_false(value: &bool) -> bool {
    !*value
}
