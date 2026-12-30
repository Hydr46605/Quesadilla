use std::sync::OnceLock;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use sqlx::AnyPool;
use tokio::sync::mpsc;
use tokio::time::timeout;
use torero::components::Card;
use torero::ids::{MatadorId, ServerId};
use torero::messages::MessagePayload;
use torero::{Client, ServerCache};

use super::language::{Language, tr};
use super::session::Scope;

#[derive(Clone, Copy)]
#[repr(u8)]
pub(super) enum Event {
    Join = 0,
    Leave = 1,
    Warning = 2,
    Kick = 3,
    Ban = 4,
    Unban = 5,
    Add = 6,
    Remove = 7,
    Verified = 8,
    Failed = 9,
    Raid = 10,
    Lock = 11,
    Access = 12,
}

impl Event {
    pub const ALL: [Self; 13] = [
        Self::Join,
        Self::Leave,
        Self::Warning,
        Self::Kick,
        Self::Ban,
        Self::Unban,
        Self::Add,
        Self::Remove,
        Self::Verified,
        Self::Failed,
        Self::Raid,
        Self::Lock,
        Self::Access,
    ];

    pub fn bit(self) -> i64 {
        1 << self as u8
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Join => tr("On join", "Ingressi"),
            Self::Leave => tr("On leave", "Uscite"),
            Self::Warning => tr("Warnings", "Avvisi"),
            Self::Kick => tr("Kick", "Espulsioni"),
            Self::Ban => tr("Ban", "Ban"),
            Self::Unban => tr("Unban", "Revoche ban"),
            Self::Add => tr("Role added", "Ruolo assegnato"),
            Self::Remove => tr("Role removed", "Ruolo rimosso"),
            Self::Verified => tr("Verification", "Verifica"),
            Self::Failed => tr("Failed verification", "Verifica fallita"),
            Self::Raid => "Anti-raid",
            Self::Lock => "Lockdown",
            Self::Access => tr("Role → action", "Ruolo → azione"),
        }
    }
}

pub(super) fn timestamp() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_micros() as i64
}

// No free-form text: reasons, codes, names and ticket bodies never enter the queue.
struct Notice {
    server: ServerId,
    kind: Event,
    actor: Option<MatadorId>,
    target: Option<MatadorId>,
    action: &'static str,
    created: i64,
}

#[derive(Default)]
pub(crate) struct Logbook(OnceLock<mpsc::Sender<Notice>>);

impl Logbook {
    pub(super) fn start(&self, pool: AnyPool, directory: ServerCache, client: Client) {
        let (tx, mut rx) = mpsc::channel::<Notice>(128);
        self.0.set(tx).expect("one log queue per listener");
        tokio::spawn(async move {
            while let Some(notice) = rx.recv().await {
                if !matches!(
                    timeout(
                        Duration::from_secs(10),
                        notice.deliver(&pool, &directory, &client)
                    )
                    .await,
                    Ok(Ok(()))
                ) {
                    tracing::warn!("log notification unavailable");
                }
            }
        });
    }

    pub(super) fn staff(
        &self,
        scope: &Scope,
        kind: Event,
        target: Option<&MatadorId>,
        action: &'static str,
    ) {
        self.send(&scope.server, kind, Some(&scope.person), target, action);
    }

    pub(super) fn send(
        &self,
        server: &ServerId,
        kind: Event,
        actor: Option<&MatadorId>,
        target: Option<&MatadorId>,
        action: &'static str,
    ) {
        if let Some(queue) = self.0.get()
            && queue
                .try_send(Notice {
                    server: server.clone(),
                    kind,
                    actor: actor.cloned(),
                    target: target.cloned(),
                    action,
                    created: timestamp(),
                })
                .is_err()
        {
            tracing::warn!("log queue unavailable");
        }
    }
}

impl Notice {
    async fn deliver(
        &self,
        pool: &AnyPool,
        directory: &ServerCache,
        client: &Client,
    ) -> sqlx::Result<()> {
        let server = self.server.as_str();
        let channels = sqlx::query_as::<_, (String, String, i64)>(
            "SELECT channel_id,owner_id,revision FROM log_channels WHERE server_id=$1
             AND (events & CAST($2 AS BIGINT))<>0 AND changed_at<=$3",
        )
        .bind(server)
        .bind(self.kind.bit())
        .bind(self.created)
        .fetch_all(pool)
        .await?;
        if channels.is_empty() {
            return Ok(());
        }
        let lang = sqlx::query_scalar::<_, String>(
            "SELECT language FROM server_language WHERE server_id=$1",
        )
        .bind(server)
        .fetch_optional(pool)
        .await?
        .as_deref()
        .and_then(Language::parse)
        .unwrap_or_default();
        let payload = lang
            .scope(async {
                let mut card = Card::new().title(self.kind.label()).text(self.action);
                if let Some(actor) = &self.actor {
                    card = card.field(tr("Actor", "Autore"), actor.as_str());
                }
                if let Some(target) = &self.target {
                    card = card.field(tr("Target", "Destinatario"), target.as_str());
                }
                MessagePayload::default().without_previews().with_card(card)
            })
            .await;
        for (id, owner, revision) in channels {
            let Ok(channel) = MatadorId::parse(&id) else {
                continue;
            };
            let current = sqlx::query_scalar::<_, i64>(
                "SELECT revision FROM log_channels WHERE server_id=$1 AND channel_id=$2",
            )
            .bind(server)
            .bind(&id)
            .fetch_optional(pool)
            .await?;
            if current != Some(revision)
                || !directory.server(&self.server).is_some_and(|s| {
                    s.owner_id().is_some_and(|o| o.as_str() == owner)
                        && s.text_channels().contains_key(&channel)
                })
            {
                continue;
            }
            if !matches!(
                timeout(
                    Duration::from_secs(2),
                    client.send_message(&channel, &payload)
                )
                .await,
                Ok(Ok(()))
            ) {
                tracing::warn!("log channel unavailable; not retrying");
            }
        }
        Ok(())
    }
}
