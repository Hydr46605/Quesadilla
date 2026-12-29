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
            Self::Goodbye => tr("Goodbye", "Arrivederci"),
        }
    }

    pub fn event(self) -> &'static str {
        match self {
            Self::Welcome => tr("On join", "All'ingresso"),
            Self::Goodbye => tr("On leave", "All'uscita"),
        }
    }

    pub fn question(self) -> &'static str {
        match self {
            Self::Welcome => tr(
                "Where should I welcome new members?",
                "In quale canale accogliamo chi entra?",
            ),
            Self::Goodbye => tr(
                "Where should I post when someone leaves?",
                "Dove salutiamo chi se ne va?",
            ),
        }
    }

    pub fn preset(self, channel: &MatadorId) -> Greeting {
        let (title, body) = match self {
            Self::Welcome => (
                tr("You're in!", "Eccoti qui!"),
                tr(
                    "Pick a channel and say hello. We're glad you're here.",
                    "Che bello averti qui! Quando vuoi, passa a presentarti.",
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
            "none" | "nessuna" => (None, Theme::Mono),
            "default" | "predefinita" => (None, Theme::Signature),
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
                tr("Illustrated card", "Con illustrazione")
            }
            Theme::Signature | Theme::Mono => tr("Card without image", "Senza immagine"),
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
                .replace("{username}", "")
                .replace("{server_name}", "")
                .contains(['{', '}'])
            {
                return Err(tr(
                    "Use {username}, {server_name}, {user_id} or {server_id}.",
                    "Usa {username}, {server_name}, {user_id} o {server_id}.",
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
        self.render_member(settings, server, user, None)
    }

    pub fn render_member(
        &self,
        settings: &ServerSettings,
        server: &ServerId,
        user: &MatadorId,
        observed: Option<&str>,
    ) -> Result<Rendered> {
        let snapshot = settings.admins.directory.server(server);
        let username = observed.or_else(|| snapshot.as_ref()?.username(user));
        let names = Names {
            user_id: user.as_str(),
            server_id: server.as_str(),
            username: display(username, user.as_str()),
            server_name: display(snapshot.as_ref().and_then(|s| s.name()), server.as_str()),
        };
        let (title, body) = (
            names.expand(&self.title, 200),
            names.expand(&self.body, 1500),
        );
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

fn display(raw: Option<&str>, fallback: &str) -> String {
    let name: String = raw
        .unwrap_or_default()
        .trim()
        .chars()
        .filter(|c| !c.is_control() && !matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
        .map(|c| match c {
            '@' => '＠',
            '<' => '‹',
            '>' => '›',
            '{' => '(',
            '}' => ')',
            _ => c,
        })
        .take(64)
        .collect();
    if name.trim().is_empty() {
        fallback.into()
    } else {
        name
    }
}

struct Names<'a> {
    user_id: &'a str,
    server_id: &'a str,
    username: String,
    server_name: String,
}

impl Names<'_> {
    fn expand(&self, text: &str, limit: usize) -> String {
        // Values are data, not nested template expressions.
        let mut parts = text.split('{');
        let mut output = parts.next().unwrap_or_default().to_owned();
        for part in parts {
            if let Some((key, rest)) = part.split_once('}') {
                let value = match key {
                    "user_id" => self.user_id,
                    "server_id" => self.server_id,
                    "username" => &self.username,
                    "server_name" => &self.server_name,
                    _ => "",
                };
                output.push_str(value);
                output.push_str(rest);
            }
        }
        if let Some((index, _)) = output.char_indices().nth(limit) {
            output.truncate(index);
            output.pop();
            output.push('…');
        }
        output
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
