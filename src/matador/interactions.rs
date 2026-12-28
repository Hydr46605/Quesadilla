use std::fmt;

use serde::{Deserialize, Serialize};

use crate::error::{QuesadillaError, Result};

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct InteractionToken(String);

impl InteractionToken {
    pub fn parse(value: &str) -> Result<Self> {
        if value.is_empty() || value.chars().any(char::is_control) {
            return Err(QuesadillaError::InvalidInteractionToken);
        }
        Ok(Self(value.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for InteractionToken {
    type Error = QuesadillaError;

    fn try_from(value: String) -> Result<Self> {
        Self::parse(&value)
    }
}

impl From<InteractionToken> for String {
    fn from(value: InteractionToken) -> Self {
        value.0
    }
}

impl fmt::Debug for InteractionToken {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("InteractionToken(<redacted>)")
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct InteractionResponse {
    pub content: String,
    #[serde(skip_serializing_if = "should_skip_private")]
    pub private: bool,
}

impl InteractionResponse {
    pub fn public_message(content: impl Into<String>) -> Self {
        Self {
            content: content.into(),
            private: false,
        }
    }

    pub fn private_message(content: impl Into<String>) -> Self {
        Self {
            content: content.into(),
            private: true,
        }
    }
}

fn should_skip_private(value: &bool) -> bool {
    !*value
}
