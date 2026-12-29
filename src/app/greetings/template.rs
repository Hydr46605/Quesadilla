use torero::components::Card;
use torero::ids::{MatadorId, ServerId};
use torero::messages::MessagePayload;
use torero::{Reply, Result};

use crate::app::language::tr;
use crate::app::ui;
use crate::config::{ServerSettings, artwork};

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
            Self::Welcome => tr("Welcome", "Benvenuto"),
            Self::Goodbye => tr("Goodbye", "Saluto finale"),
        }
    }

    pub fn preset(self, channel: &MatadorId) -> Greeting {
        let (title, body) = match self {
            Self::Welcome => (
                tr("You're in!", "Eccoti qui!"),
                tr(
                    "Pick a channel and say hello. We're glad you're here.",
                    "Scegli un canale e presentati. Che bello averti qui!",
                ),
            ),
            Self::Goodbye => (
                tr("See you around.", "A presto!"),
                tr(
                    "Thanks for spending time with us. The door is always open.",
                    "Grazie per il tempo passato insieme. La porta resta aperta.",
                ),
            ),
        };
        Greeting {
            kind: self,
            channel: channel.clone(),
            title: title.into(),
            body: body.into(),
            theme: Theme::Signature,
            custom_picture: None,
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
    pub custom_picture: Option<String>,
    pub enabled: bool,
    pub revision: i64,
}

impl Greeting {
    pub fn set_picture(&mut self, input: &str) -> std::result::Result<(), &'static str> {
        let (picture, theme) = match input.trim() {
            "none" => (None, Theme::Mono),
            "default" => (None, Theme::Signature),
            value => (
                Some(artwork::media_key(value).ok_or_else(ui::invalid_image)?),
                Theme::Signature,
            ),
        };
        self.custom_picture = picture;
        self.theme = theme;
        Ok(())
    }

    fn picture<'a>(&'a self, settings: &'a ServerSettings) -> Option<&'a str> {
        if let Some(key) = &self.custom_picture {
            return Some(key);
        }
        match self.kind {
            Kind::Welcome => settings.welcome.as_deref(),
            Kind::Goodbye => settings.goodbye.as_deref(),
        }
    }

    pub fn style_label(&self, settings: &ServerSettings) -> &'static str {
        match self.theme {
            Theme::Signature if self.custom_picture.is_some() => {
                tr("Custom image", "Immagine personalizzata")
            }
            Theme::Signature if self.picture(settings).is_some() => {
                tr("Illustrated card", "Card illustrata")
            }
            Theme::Signature | Theme::Mono => tr("Card without image", "Card senza immagine"),
            Theme::Plain => tr("Plain text", "Testo semplice"),
        }
    }

    pub fn cycle_style(&mut self, settings: &ServerSettings) {
        self.theme = match (self.theme, self.picture(settings)) {
            (Theme::Signature | Theme::Mono, None) => Theme::Plain,
            _ => self.theme.next(),
        }
    }

    pub fn set_text(&mut self, title: &str, body: &str) -> std::result::Result<(), &'static str> {
        let title = title.trim();
        let body = body.trim().replace("\r\n", "\n");
        if !(1..=80).contains(&title.chars().count()) || title.chars().any(char::is_control) {
            return Err(tr(
                "Use a one-line title of 1 to 80 characters.",
                "Il titolo deve stare su una riga, da 1 a 80 caratteri.",
            ));
        }
        if !(1..=800).contains(&body.chars().count())
            || body.chars().any(|c| c.is_control() && c != '\n')
        {
            return Err(tr(
                "Use a message of 1 to 800 characters.",
                "Scrivi un messaggio da 1 a 800 caratteri.",
            ));
        }
        for text in [title, body.as_str()] {
            if text.contains('@') {
                return Err(tr(
                    "Leave out @ and mentions. Greetings should not ping anyone.",
                    "Rimuovi @ e menzioni per evitare notifiche.",
                ));
            }
            if text
                .replace("{user_id}", "")
                .replace("{server_id}", "")
                .contains(['{', '}'])
            {
                return Err(tr(
                    "Only {user_id} and {server_id} are supported. Both insert numbers.",
                    "Puoi usare solo {user_id} e {server_id}. Entrambi inseriscono numeri.",
                ));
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
        let picture = self
            .picture(settings)
            .filter(|_| self.theme == Theme::Signature);
        let card = Card::new().title(title).text(body);
        Ok(Rendered::Card(ui::illustrated(card, picture)?))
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
