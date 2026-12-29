use torero::components::Card;
use torero::ids::{MatadorId, ServerId};
use torero::messages::MessagePayload;
use torero::{Reply, Result};

use crate::config::ServerSettings;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Welcome,
    Goodbye,
}

impl Kind {
    pub fn key(self) -> &'static str {
        match self {
            Self::Welcome => "welcome",
            Self::Goodbye => "goodbye",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Welcome => "Welcome",
            Self::Goodbye => "Goodbye",
        }
    }

    pub fn preset(self, channel: &MatadorId) -> Greeting {
        let (title, body) = match self {
            Self::Welcome => (
                "You're in!",
                "Pick a channel and say hello. We're glad you're here.",
            ),
            Self::Goodbye => (
                "See you around.",
                "Thanks for spending time with us. The door is always open.",
            ),
        };
        Greeting {
            kind: self,
            channel: channel.clone(),
            title: title.into(),
            body: body.into(),
            theme: Theme::Signature,
            enabled: false,
            revision: 0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Theme {
    Signature,
    Mono,
    Plain,
}

impl Theme {
    pub fn key(self) -> &'static str {
        match self {
            Self::Signature => "signature",
            Self::Mono => "mono",
            Self::Plain => "plain",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Signature => Self::Mono,
            Self::Mono => Self::Plain,
            Self::Plain => Self::Signature,
        }
    }
}

#[derive(Clone)]
pub(super) struct Greeting {
    pub kind: Kind,
    pub channel: MatadorId,
    pub title: String,
    pub body: String,
    pub theme: Theme,
    pub enabled: bool,
    pub revision: i64,
}

impl Greeting {
    pub fn set_text(&mut self, title: &str, body: &str) -> std::result::Result<(), &'static str> {
        let title = title.trim();
        let body = body.trim().replace("\r\n", "\n");
        if !(1..=80).contains(&title.chars().count()) || title.chars().any(char::is_control) {
            return Err("Use a one-line title of 1 to 80 characters.");
        }
        if !(1..=800).contains(&body.chars().count())
            || body.chars().any(|c| c.is_control() && c != '\n')
        {
            return Err("Use a message of 1 to 800 characters.");
        }
        for text in [title, body.as_str()] {
            if text.contains('@') {
                return Err("Leave out @ and mentions. Greetings should not ping anyone.");
            }
            if text
                .replace("{user_id}", "")
                .replace("{server_id}", "")
                .contains(['{', '}'])
            {
                return Err("Only {user_id} and {server_id} are supported. Both insert numbers.");
            }
        }
        self.title = title.into();
        self.body = body;
        Ok(())
    }

    pub fn render(
        &self,
        settings: &ServerSettings,
        server: &ServerId,
        user: &MatadorId,
    ) -> Result<Rendered> {
        let expand = |text: &str| {
            text.replace("{user_id}", user.as_str())
                .replace("{server_id}", server.as_str())
        };
        let (title, body) = (expand(&self.title), expand(&self.body));
        if self.theme == Theme::Plain {
            return Ok(Rendered::Text(format!("{title}\n{body}")));
        }
        let (accent, picture) = match self.kind {
            Kind::Welcome => ("#69e4b4", &settings.welcome),
            Kind::Goodbye => ("#ffb573", &settings.goodbye),
        };
        let mut card = Card::new().title(title).text(body);
        if self.theme == Theme::Signature {
            card = card.color(accent)?;
            if let Some(key) = picture {
                card = card.picture(key)?;
            }
        } else {
            card = card.color("#bfc1ca")?;
        }
        Ok(Rendered::Card(card))
    }
}

pub(super) enum Rendered {
    Text(String),
    Card(Card),
}

impl Rendered {
    pub fn preview(self, caption: String) -> Reply {
        match self {
            Self::Text(text) => Reply::private_message(format!("{caption}\n\n{text}")),
            Self::Card(card) => Reply::private_message(caption).with_card(card),
        }
        .without_previews()
    }

    pub fn payload(self) -> MessagePayload {
        match self {
            Self::Text(text) => MessagePayload::new(text),
            Self::Card(card) => MessagePayload::default().with_card(card),
        }
        .without_previews()
    }
}
