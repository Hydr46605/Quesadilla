use serde::Serialize;

use crate::matador::commands::{CommandOption, PermissionMask};

#[must_use]
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct CommandDefinition {
    name: String,
    about: String,
    #[serde(skip_serializing_if = "CommandKind::is_chat")]
    kind: CommandKind,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    options: Vec<CommandOption>,
    #[serde(skip_serializing_if = "PermissionMask::is_zero")]
    needs: PermissionMask,
}

// Construction and read-only catalog access share the same serialized command shape.
impl CommandDefinition {
    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn description(&self) -> &str {
        &self.about
    }

    pub(crate) fn is_restricted(&self) -> bool {
        !self.needs.is_zero()
    }

    pub fn chat(name: impl Into<String>, about: impl Into<String>) -> Self {
        Self::new(name, about, CommandKind::Chat)
    }

    pub fn message(name: impl Into<String>, about: impl Into<String>) -> Self {
        Self::new(name, about, CommandKind::Message)
    }

    pub fn person(name: impl Into<String>, about: impl Into<String>) -> Self {
        Self::new(name, about, CommandKind::Person)
    }

    pub fn with_option(mut self, option: CommandOption) -> Self {
        self.options.push(option);
        self
    }

    pub fn needs(mut self, permissions: PermissionMask) -> Self {
        self.needs = permissions;
        self
    }

    fn new(name: impl Into<String>, about: impl Into<String>, kind: CommandKind) -> Self {
        Self {
            name: name.into(),
            about: about.into(),
            kind,
            options: Vec::new(),
            needs: PermissionMask::zero(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum CommandKind {
    #[default]
    Chat,
    Message,
    Person,
}

impl CommandKind {
    fn is_chat(&self) -> bool {
        matches!(self, Self::Chat)
    }
}
