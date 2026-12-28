use std::fmt;

use crate::error::{QuesadillaError, Result};

#[derive(PartialEq, Eq)]
pub struct BotToken(String);

impl BotToken {
    pub fn parse(value: &str) -> Result<Self> {
        if value.is_empty() || !value.chars().all(|character| character.is_ascii_graphic()) {
            return Err(QuesadillaError::InvalidBotToken);
        }
        Ok(Self(value.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for BotToken {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("BotToken(<redacted>)")
    }
}
