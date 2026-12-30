use std::collections::HashMap;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use tokio::sync::Mutex;
use tokio::time::Instant;
use torero::ids::{MatadorId, ServerId};
use torero::{Context, Reply};

use super::language::tr;
use super::ui;
use crate::config::ServerSettings;

#[derive(Clone, PartialEq, Eq, Hash)]
pub(super) struct Scope {
    pub server: ServerId,
    pub person: MatadorId,
    pub channel: MatadorId,
    pub admin: bool,
}

impl Scope {
    pub async fn activated(&self, settings: &ServerSettings, pool: &sqlx::AnyPool) -> bool {
        if !settings.admins.public || settings.admins.assignees(&self.server).next().is_some() {
            return true;
        }
        let lookup = sqlx::query_scalar::<_, i64>(
            "SELECT revision FROM setup_checklists WHERE server_id=$1",
        )
        .bind(self.server.as_str())
        .fetch_optional(pool);
        matches!(
            tokio::time::timeout(Duration::from_millis(300), lookup).await,
            Ok(Ok(Some(_)))
        )
    }

    pub fn current(ctx: &Context, settings: &ServerSettings) -> Option<Self> {
        let ids = ctx.ids();
        let server = ids.server_id.clone()?;
        if !settings.admins.serves(&server) {
            return None;
        }
        Some(Self {
            server,
            person: ids.person_id.clone()?,
            channel: ids.channel_id.clone()?,
            admin: settings.admins.permits(ids),
        })
    }
}

struct Slot<T> {
    id: MatadorId,
    expires: Instant,
    value: T,
}

pub(super) struct Pending<T>(Mutex<HashMap<Scope, Slot<T>>>);

impl<T> Pending<T> {
    pub fn new() -> Self {
        Self(Mutex::default())
    }

    pub async fn offer(&self, scope: &Scope, ctx: &Context, value: T) -> bool {
        let mut slots = self.0.lock().await;
        slots.retain(|_, s| s.expires > Instant::now());
        if slots.len() >= 256 && !slots.contains_key(scope) {
            return false;
        }
        slots.insert(
            scope.clone(),
            Slot {
                id: ctx.interaction_id().clone(),
                expires: Instant::now() + Duration::from_secs(300),
                value,
            },
        );
        true
    }

    pub async fn take(&self, scope: &Scope, id: &str) -> Option<T> {
        let mut slots = self.0.lock().await;
        if slots.get(scope)?.id.as_str() != id {
            return None;
        }
        let slot = slots.remove(scope)?;
        (slot.expires > Instant::now()).then_some(slot.value)
    }
}

/// Owner-plus-permission check for server configuration surfaces. The server
/// snapshot proves ownership and channel visibility; the interaction grants
/// the management bit. `scope.admin` remains necessary so a public install
/// cannot be configured by every owner unless the listener policy allows it.
pub(super) fn owner_manager(
    settings: &ServerSettings,
    ctx: &Context,
    scope: &Scope,
    permission: torero::commands::PermissionMask,
) -> bool {
    let Some(server) = settings.admins.directory.server(&scope.server) else {
        return false;
    };
    scope.admin
        && server.owner_id() == Some(&scope.person)
        && server.text_channels().contains_key(&scope.channel)
        && server
            .channel_ids()
            .is_some_and(|ids| ids.contains(&scope.channel))
        && ctx.ids().permissions.is_some_and(|bits| {
            bits.contains(torero::commands::PermissionMask::ADMINISTRATOR)
                || bits.contains(permission)
        })
}

pub(super) fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}

pub(super) fn age(timestamp: i64) -> String {
    let minutes = (now() - timestamp).max(0) / 60;
    match minutes {
        0 => tr("just now", "ora").into(),
        1..60 => format!("{minutes} {}", tr("min ago", "min fa")),
        60..1440 => format!("{} {}", minutes / 60, tr("h ago", "ore fa")),
        _ => format!("{} {}", minutes / 1440, tr("d ago", "gg fa")),
    }
}

pub(super) fn input<'a>(ctx: &'a Context, key: &str, max: usize) -> Option<&'a str> {
    let s = ctx.text_option(key)?.trim();
    (!s.is_empty()
        && s.chars().count() <= max
        && !s.chars().any(|c| {
            (c.is_control() && c != '\n')
                || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
        }))
    .then_some(s)
}

pub(super) fn display(raw: &str) -> String {
    raw.replace('@', "＠").replace('<', "‹").replace('>', "›")
}

pub(super) fn denied() -> Reply {
    ui::note(
        tr("Access unavailable", "Accesso non disponibile"),
        tr(
            "This action isn't available to you here.",
            "Non puoi eseguire questa azione qui.",
        ),
    )
}

pub(super) fn stale() -> Reply {
    ui::note(
        tr("Refresh required", "Aggiorna la schermata"),
        tr(
            "Open the command again to see the latest changes.",
            "Riapri il comando per vedere le ultime modifiche.",
        ),
    )
}

pub(super) fn uncertain() -> Reply {
    ui::note(
        tr("Unable to confirm", "Operazione non confermata"),
        tr(
            "Check the current status before trying again.",
            "Controlla lo stato attuale prima di riprovare.",
        ),
    )
}
