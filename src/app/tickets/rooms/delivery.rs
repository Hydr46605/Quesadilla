use sqlx::AnyPool;
use tokio::sync::{mpsc, oneshot};
use torero::Client;
use torero::commands::PermissionMask;
use torero::ids::MatadorId;
use torero::resources::{Overwrite, Target};

use super::panel;
use super::store::Rooms;
use super::{GRACE, RoomConfig};
use crate::app::language::Language;
use crate::app::session::Scope;
use crate::config::ServerSettings;

pub fn access() -> PermissionMask {
    PermissionMask::VIEW_CHANNELS | PermissionMask::SEND_MESSAGES | PermissionMask::READ_HISTORY
}

pub fn read_only() -> PermissionMask {
    PermissionMask::VIEW_CHANNELS | PermissionMask::READ_HISTORY
}

/// The requester overwrite for each lifecycle state. Archived rows lose access.
pub fn member_rule(requester: &str, state: &str) -> Option<Overwrite> {
    let id = MatadorId::parse(requester).ok()?;
    let (allow, deny) = match state {
        "open" => (access(), PermissionMask::zero()),
        "closed" => (read_only(), PermissionMask::SEND_MESSAGES),
        _ => (
            PermissionMask::zero(),
            PermissionMask::VIEW_CHANNELS | PermissionMask::SEND_MESSAGES,
        ),
    };
    Overwrite::new(Target::Member(id), allow, deny).ok()
}

fn creation_rules(
    server: &str,
    requester: &str,
    staff: &MatadorId,
    bot: &MatadorId,
) -> Option<Vec<Overwrite>> {
    let everyone = Overwrite::new(
        Target::Role(MatadorId::parse(server).ok()?),
        PermissionMask::zero(),
        PermissionMask::VIEW_CHANNELS,
    )
    .ok()?;
    let member = |raw: &str| {
        Overwrite::new(
            Target::Member(MatadorId::parse(raw).ok()?),
            access(),
            PermissionMask::zero(),
        )
        .ok()
    };
    let role = |id: &MatadorId| {
        Overwrite::new(Target::Role(id.clone()), access(), PermissionMask::zero()).ok()
    };
    Some(vec![
        everyone,
        member(requester)?,
        role(staff)?,
        member(bot.as_str())?,
    ])
}

pub enum Outcome {
    Created(String),
    Pending,
}

pub struct Work {
    pub scope: Scope,
    pub ticket: String,
    pub number: i64,
    pub config: RoomConfig,
}

pub struct Job {
    pub work: Work,
    pub lang: Language,
    pub done: oneshot::Sender<Outcome>,
}

/// Bounded creation queue. The sender lives only here: when the desk is
/// dropped the channel closes and the worker terminates, releasing the pool.
#[derive(Clone)]
pub struct RoomJobs(mpsc::Sender<Job>);

struct Delivery {
    pool: AnyPool,
    settings: std::sync::Arc<ServerSettings>,
    client: Client,
}

impl RoomJobs {
    pub fn start(pool: AnyPool, settings: std::sync::Arc<ServerSettings>, client: Client) -> Self {
        let (queue, mut receiver) = mpsc::channel::<Job>(32);
        let delivery = Delivery {
            pool,
            settings,
            client,
        };
        tokio::spawn(async move {
            while let Some(job) = receiver.recv().await {
                delivery.deliver(job).await;
            }
        });
        Self(queue)
    }

    pub fn dispatch(&self, job: Job) -> bool {
        self.0.try_send(job).is_ok()
    }
}

impl Delivery {
    async fn deliver(&self, job: Job) {
        let lang = job.lang;
        let done = job.done;
        let outcome = lang.scope(self.create(job.work)).await;
        // The foreground waiter may be gone; the write already happened either way.
        let _ = done.send(outcome);
    }

    /// Create exactly once. Every recheck happens before the POST; afterwards
    /// an ambiguous outcome is recorded as uncertain and never replayed.
    async fn create(&self, job: Work) -> Outcome {
        let Work {
            scope,
            ticket,
            number,
            config,
        } = job;
        let rooms = Rooms(self.pool.clone());
        let Some(room) = rooms.find(&scope, &ticket).await.ok().flatten() else {
            return Outcome::Pending;
        };
        // Still reserved and fresh: an abandoned or stale reservation is never
        // written to Matador. Stale rows stay visible for admin recovery.
        if room.state != "creating" {
            return Outcome::Pending;
        }
        if room.updated + GRACE <= crate::app::session::now() {
            return Outcome::Pending;
        }
        // The template must still load at the frozen revision. Nothing was
        // written yet, so a stale template frees the slot instead of creating
        // an uncertain reservation.
        let revision =
            sqlx::query_scalar::<_, i64>("SELECT revision FROM support_desks WHERE server_id=$1")
                .bind(scope.server.as_str())
                .fetch_optional(&self.pool)
                .await;
        if revision.ok().flatten() != Some(room.template_revision) {
            let _ = rooms.drop_reservation(&scope, &ticket).await;
            return Outcome::Pending;
        }
        // Paused intake or a guard lockdown refuse the write before it happens.
        let accepting = sqlx::query_scalar::<_, i64>(
            "SELECT CAST(1 AS BIGINT) FROM ticket_settings WHERE server_id=$1 AND accepting=0",
        )
        .bind(scope.server.as_str())
        .fetch_optional(&self.pool)
        .await;
        let frozen = crate::app::guard::frozen(&self.pool, &scope.server)
            .await
            .unwrap_or(true);
        if frozen || !matches!(accepting, Ok(None)) {
            let _ = rooms.drop_reservation(&scope, &ticket).await;
            return Outcome::Pending;
        }
        let Some(server) = self.settings.admins.directory.server(&scope.server) else {
            let _ = rooms.drop_reservation(&scope, &ticket).await;
            return Outcome::Pending;
        };
        // Frozen membership: the category must still be a category and the
        // staff role must still exist in the server snapshot.
        let category = server.channel_description(&config.category);
        if category.is_none_or(|c| c.kind != "category")
            || !server
                .roles()
                .is_some_and(|roles| roles.contains_key(&config.staff))
        {
            let _ = rooms.drop_reservation(&scope, &ticket).await;
            return Outcome::Pending;
        }
        let Some(bot) = self.settings.admins.directory.bot_id() else {
            let _ = rooms.drop_reservation(&scope, &ticket).await;
            return Outcome::Pending;
        };
        let Some(rules) = creation_rules(
            scope.server.as_str(),
            scope.person.as_str(),
            &config.staff,
            &bot,
        ) else {
            let _ = rooms.drop_reservation(&scope, &ticket).await;
            return Outcome::Pending;
        };
        // Channel IDs known before the write. A receipt naming one of them is
        // a pre-existing channel, never the fresh ticket channel.
        let known: std::collections::HashSet<String> = server
            .channel_ids()
            .map(|ids| ids.iter().map(|id| id.as_str().to_owned()).collect())
            .unwrap_or_default();
        let name = format!("{}-{:04}", config.prefix, number);
        let created = self
            .client
            .server(&scope.server)
            .create_text_channel(&name, &config.category, &rules)
            .await;
        let id = match created {
            Ok(id)
                if id.as_str() != scope.channel.as_str()
                    && id.as_str() != scope.server.as_str()
                    && id != config.category
                    && !known.contains(id.as_str()) =>
            {
                id
            }
            // Any other outcome means the create may have happened. Never replay
            // it: an operator checks the server before abandoning the reservation.
            _ => {
                let _ = rooms.uncertain(&scope, &ticket).await;
                return Outcome::Pending;
            }
        };
        if !matches!(rooms.confirm(&scope, &ticket, id.as_str()).await, Ok(true)) {
            let _ = rooms.uncertain(&scope, &ticket).await;
            return Outcome::Pending;
        }
        self.settings.logbook.ticket(
            &scope.server,
            Some(&scope.person),
            number,
            crate::app::logbook::TicketEvent::Opened,
        );
        // The channel exists and is stored; the panel post is best-effort. A
        // failed or unreceipted post leaves panel_id NULL and /ticket in the
        // channel rebuilds the controls, so it is never retried blindly here.
        if let Ok(Some(room)) = rooms.find(&scope, &ticket).await
            && let Ok(Some(message)) = self
                .client
                .channel(&id)
                .send(&panel::panel(&self.settings, &room))
                .await
        {
            let _ = rooms.set_panel(&scope, &ticket, message.id.as_str()).await;
        }
        Outcome::Created(id.as_str().to_owned())
    }
}
