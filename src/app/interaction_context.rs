use crate::error::Result;
use crate::matador::events::{
    InteractionContextIds, InteractionEvent, InteractionKind, InteractionOptionValue,
};
use crate::matador::ids::MatadorId;

// Cohesive read model: these accessors expose different views of the same immutable interaction.
pub struct InteractionContext {
    interaction: InteractionEvent,
}

// 73 lines: the accessors expose one immutable interaction view; splitting them would duplicate ownership.
impl InteractionContext {
    pub fn new(interaction: InteractionEvent) -> Self {
        Self { interaction }
    }

    pub fn kind(&self) -> Option<InteractionKind> {
        self.interaction.kind
    }

    pub fn name(&self) -> Option<&str> {
        self.interaction.name.as_deref()
    }

    pub fn values(&self) -> &[String] {
        &self.interaction.values
    }

    pub fn ids(&self) -> &InteractionContextIds {
        &self.interaction.context
    }

    pub fn text_option(&self, name: &str) -> Option<&str> {
        match self.interaction.options.get(name) {
            Some(InteractionOptionValue::Text(text)) => Some(text),
            _ => None,
        }
    }

    pub fn number_option(&self, name: &str) -> Option<f64> {
        match self.interaction.options.get(name) {
            Some(InteractionOptionValue::Number(number)) => Some(*number),
            _ => None,
        }
    }

    pub fn flag_option(&self, name: &str) -> Option<bool> {
        match self.interaction.options.get(name) {
            Some(InteractionOptionValue::Flag(flag)) => Some(*flag),
            _ => None,
        }
    }

    pub fn matador_id_option(&self, name: &str) -> Result<Option<MatadorId>> {
        match self.text_option(name) {
            Some(value) => MatadorId::parse(value).map(Some),
            None => Ok(None),
        }
    }

    pub fn component_argument(&self) -> Option<&str> {
        self.name()
            .and_then(|name| name.split_once(':').map(|(_, argument)| argument))
            .filter(|argument| !argument.is_empty())
    }

    pub fn is_command(&self) -> bool {
        matches!(
            self.kind(),
            Some(InteractionKind::Chat | InteractionKind::Message | InteractionKind::Person)
        )
    }

    pub fn is_component(&self) -> bool {
        matches!(
            self.kind(),
            Some(InteractionKind::Button | InteractionKind::Menu | InteractionKind::Form)
        )
    }

    pub fn is_suggestion(&self) -> bool {
        matches!(self.kind(), Some(InteractionKind::Suggest))
    }
}
