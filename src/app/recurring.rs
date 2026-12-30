mod panel;
mod store;
#[cfg(test)]
mod tests;
mod worker;

use std::sync::Arc;
use std::time::Duration;

use sqlx::AnyPool;
use tokio::time::timeout;
use torero::commands::PermissionMask as Mask;
use torero::components::Card;
use torero::ids::{MatadorId, ServerId};
use torero::messages::MessagePayload;
use torero::{Client, Context, Result as ToreroResult, Router};

use super::language::tr;
use super::session::{self, Pending, Scope};
use super::ui;
use crate::config::ServerSettings;

pub(crate) const MAX_ACTIVE_PER_SERVER: usize = 25;
pub(crate) const MAX_ACTIVE_PER_CHANNEL: usize = 10;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Mention {
    None,
    Here,
    Everyone,
    Role(MatadorId),
}

impl Mention {
    fn key(&self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Here => "here",
            Self::Everyone => "everyone",
            Self::Role(_) => "role",
        }
    }

    fn role(&self) -> Option<&MatadorId> {
        match self {
            Self::Role(role) => Some(role),
            _ => None,
        }
    }

    fn parse(kind: &str, role: Option<&str>) -> sqlx::Result<Self> {
        match (kind, role) {
            ("none", None) => Ok(Self::None),
            ("here", None) => Ok(Self::Here),
            ("everyone", None) => Ok(Self::Everyone),
            ("role", Some(role)) => MatadorId::parse(role)
                .map(Self::Role)
                .map_err(|_| sqlx::Error::Protocol("invalid recurring mention role".into())),
            _ => Err(sqlx::Error::Protocol(
                "invalid recurring mention target".into(),
            )),
        }
    }

    fn content(&self) -> String {
        match self {
            Self::None => String::new(),
            Self::Here => "@here".into(),
            Self::Everyone => "@everyone".into(),
            Self::Role(role) => format!("<@&{role}>"),
        }
    }

    fn mass(&self) -> bool {
        matches!(self, Self::Here | Self::Everyone)
    }

    fn label(&self) -> String {
        match self {
            Self::None => tr("None", "Nessuna").into(),
            Self::Here => "@here".into(),
            Self::Everyone => "@everyone".into(),
            Self::Role(role) => format!("{} · {role}", tr("Role", "Ruolo")),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PostState {
    Active,
    Paused,
    Blocked,
    Uncertain,
}

impl PostState {
    fn key(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Paused => "paused",
            Self::Blocked => "blocked",
            Self::Uncertain => "uncertain",
        }
    }

    fn parse(value: &str) -> sqlx::Result<Self> {
        match value {
            "active" => Ok(Self::Active),
            "paused" => Ok(Self::Paused),
            "blocked" => Ok(Self::Blocked),
            "uncertain" => Ok(Self::Uncertain),
            _ => Err(sqlx::Error::Protocol("invalid recurring state".into())),
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Active => tr("Active", "Attivo"),
            Self::Paused => tr("Paused", "In pausa"),
            Self::Blocked => tr("Blocked", "Bloccato"),
            Self::Uncertain => tr("Check needed", "Da verificare"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Post {
    pub server: ServerId,
    pub id: String,
    pub channel: MatadorId,
    pub owner: MatadorId,
    pub title: String,
    pub body: String,
    pub picture: Option<String>,
    pub color: Option<String>,
    pub mention: Mention,
    pub interval_seconds: i64,
    pub state: PostState,
    pub next_at: i64,
    pub lease_id: Option<String>,
    pub lease_until: Option<i64>,
    pub last_posted_at: Option<i64>,
    pub last_message_id: Option<String>,
    pub revision: i64,
}

impl Post {
    pub(crate) fn payload(&self) -> ToreroResult<MessagePayload> {
        let mut card = Card::new().title(&self.title).text(&self.body);
        if let Some(picture) = &self.picture {
            card = card.picture(picture)?;
        }
        if let Some(color) = &self.color {
            card = card.color(color)?;
        }
        let mention = self.mention.content();
        let payload = if mention.is_empty() {
            MessagePayload::default()
        } else {
            MessagePayload::new(mention)
        };
        Ok(payload.without_previews().with_card(card))
    }
}

pub(crate) fn valid_text(title: &str, body: &str) -> bool {
    (1..=80).contains(&title.chars().count())
        && (1..=1000).contains(&body.chars().count())
        && !title.contains('@')
        && !body.contains('@')
        && title.chars().all(|c| !c.is_control())
        && body.chars().all(|c| !c.is_control() || c == '\n')
}

pub(crate) fn valid_interval(minutes: i64) -> bool {
    (30..=10080).contains(&minutes)
}

pub(crate) fn interval_label(seconds: i64) -> String {
    let minutes = seconds / 60;
    if minutes % (24 * 60) == 0 {
        let days = minutes / (24 * 60);
        return format!("{days} {}", tr("days", "giorni"));
    }
    if minutes % 60 == 0 {
        let hours = minutes / 60;
        return format!("{hours} {}", tr("hours", "ore"));
    }
    format!("{minutes} {}", tr("minutes", "minuti"))
}

pub(crate) struct Recurring {
    pool: AnyPool,
    settings: Arc<ServerSettings>,
    client: Client,
    pending: Pending<panel::Draft>,
}

pub(crate) fn register(
    router: &mut Router,
    settings: Arc<ServerSettings>,
    pool: AnyPool,
    client: Client,
) -> ToreroResult<()> {
    let languages = settings.languages.clone();
    let recurring = Arc::new(Recurring {
        pool,
        settings,
        client,
        pending: Pending::new(),
    });
    worker::start(Arc::downgrade(&recurring));
    let handler = languages.wrap(move |ctx: Context| {
        let recurring = recurring.clone();
        async move {
            let Some(scope) = Scope::current(&ctx, &recurring.settings) else {
                return Ok(session::denied());
            };
            if !scope.activated(&recurring.settings, &recurring.pool).await {
                return Ok(session::denied());
            }
            let reply = timeout(Duration::from_secs(3), recurring.handle(&ctx, &scope)).await;
            Ok(match reply {
                Ok(Ok(reply)) => reply,
                _ => session::uncertain(),
            })
        }
    });
    router.button("posts", handler.clone())?;
    router.menu("posts", handler.clone())?;
    router.form("posts", handler)?;
    Ok(())
}

impl Recurring {
    async fn handle(&self, ctx: &Context, scope: &Scope) -> sqlx::Result<torero::Reply> {
        panel::handle(self, ctx, scope).await
    }

    fn manage_here(&self, ctx: &Context, scope: &Scope) -> bool {
        session::owner_manager(&self.settings, ctx, scope, Mask::MANAGE_SERVER)
    }

    fn page(&self, ctx: &Context, reply: torero::Reply) -> torero::Reply {
        self.settings.navigation.private_page(ctx, reply)
    }
}

pub(crate) fn back(reply: torero::Reply) -> torero::Reply {
    reply.with_button(ui::button(
        "posts",
        tr("Recurring posts", "Post ricorrenti"),
    ))
}

pub(crate) fn post_card(post: &Post) -> Card {
    Card::new()
        .title(&post.title)
        .text(&post.body)
        .field(tr("Every", "Ogni"), interval_label(post.interval_seconds))
        .field(tr("Mention", "Menzione"), post.mention.label())
        .field(tr("Status", "Stato"), post.state.label())
}
