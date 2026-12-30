use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::mpsc;
use tokio::task::JoinSet;
use tokio::time::{Instant, timeout};
use torero::Client;
use torero::events::{GatewayEvent, MemberEvent};
use torero::ids::{MatadorId, ServerId};

use super::{Kind, Store};
use crate::app::logbook::Event;
use crate::config::ServerSettings;
use crate::error::Result;

const LANES: usize = 4;
const WINDOW: Duration = Duration::from_secs(30);
const MAX_RECENT: usize = 4096;

#[derive(Clone)]
pub(crate) struct Delivery {
    store: Store,
    settings: Arc<ServerSettings>,
}

struct Job {
    member: MemberEvent,
    kind: Kind,
    arrived: Instant,
}

pub(crate) struct Workers {
    servers: Option<HashSet<ServerId>>,
    bot: Option<MatadorId>,
    lanes: Vec<mpsc::Sender<Job>>,
    tasks: JoinSet<()>,
}

impl Delivery {
    pub(super) fn new(store: Store, settings: Arc<ServerSettings>) -> Self {
        Self { store, settings }
    }

    pub(crate) fn start(self, client: Client) -> Workers {
        let mut tasks = JoinSet::new();
        let mut lanes = Vec::with_capacity(LANES);
        for _ in 0..LANES {
            let (sender, receiver) = mpsc::channel(64);
            lanes.push(sender);
            tasks.spawn(self.clone().run(client.clone(), receiver));
        }
        Workers {
            servers: self.settings.servers(),
            bot: None,
            lanes,
            tasks,
        }
    }

    async fn run(self, client: Client, mut receiver: mpsc::Receiver<Job>) {
        let mut recent = Recent::default();
        let mut sweep = tokio::time::interval(WINDOW);
        loop {
            let job = tokio::select! {
                job = receiver.recv() => match job {
                    Some(job) => job,
                    None => break,
                },
                _ = sweep.tick() => {
                    recent.0.retain(|_, (_, seen)| seen.elapsed() < WINDOW);
                    continue;
                }
            };
            if job.arrived.elapsed() > WINDOW {
                tracing::warn!("greeting expired in queue");
                continue;
            }
            if !recent.accept(&job) {
                continue;
            }
            let pool = self.store.pool();
            let (event, action) = match job.kind {
                Kind::Welcome => (Event::Join, "member.join"),
                Kind::Goodbye => (Event::Leave, "member.leave"),
            };
            self.settings.logbook.send(
                &job.member.server_id,
                event,
                None,
                Some(&job.member.user_id),
                action,
            );
            let blocked = if job.kind == Kind::Welcome {
                crate::app::guard::on_join(
                    &pool,
                    &job.member,
                    job.arrived.elapsed(),
                    &self.settings.logbook,
                )
                .await
            } else {
                crate::app::guard::frozen(&pool, &job.member.server_id).await
            };
            if !matches!(blocked, Ok(false)) {
                continue;
            }
            let onboard = async {
                if job.kind == Kind::Welcome {
                    crate::app::roles::joined(
                        &self.store.pool(),
                        &self.settings,
                        &client,
                        &job.member,
                    )
                    .await;
                }
            };
            let (result, roles) = tokio::join!(
                timeout(Duration::from_secs(12), self.send(&client, &job)),
                timeout(Duration::from_secs(12), onboard)
            );
            if roles.is_err() {
                tracing::warn!("role delivery timed out; not retrying");
            }
            match result {
                Ok(Ok(())) => {}
                Ok(Err(_)) => tracing::warn!(
                    kind = job.kind.key(),
                    "greeting failed; check settings and channel access"
                ),
                Err(_) => tracing::warn!(kind = job.kind.key(), "greeting timed out; not retrying"),
            }
        }
    }

    async fn send(&self, client: &Client, job: &Job) -> Result<()> {
        let member = &job.member;
        let Some(greeting) = self
            .store
            .read(&member.server_id, job.kind)
            .await?
            .filter(|g| g.enabled)
        else {
            return Ok(());
        };
        let message = greeting
            .render_member(
                &self.settings,
                &member.server_id,
                &member.user_id,
                member.username.as_deref(),
            )?
            .payload();
        client.send_message(&greeting.channel, &message).await?;
        Ok(())
    }
}

impl Workers {
    pub(crate) fn set_bot(&mut self, id: Option<MatadorId>) {
        self.bot = id;
    }

    pub(crate) fn submit(&self, event: GatewayEvent) {
        let (member, kind) = match event {
            GatewayEvent::MemberJoined(m) => (m, Kind::Welcome),
            GatewayEvent::MemberLeft(m) => (m, Kind::Goodbye),
            _ => return,
        };
        if self
            .servers
            .as_ref()
            .is_some_and(|servers| !servers.contains(&member.server_id))
            || self.bot.as_ref() == Some(&member.user_id)
        {
            return;
        }
        // One lane per server preserves join/leave order without blocking the gateway.
        let mut hash = DefaultHasher::new();
        member.server_id.hash(&mut hash);
        let lane = hash.finish() as usize % LANES;
        let job = Job {
            member,
            kind,
            arrived: Instant::now(),
        };
        if self.lanes[lane].try_send(job).is_err() {
            tracing::warn!(
                kind = kind.key(),
                "greeting queue unavailable; event dropped"
            );
        }
    }

    pub(crate) async fn finish(self) {
        let Self {
            lanes, mut tasks, ..
        } = self;
        drop(lanes);
        let drain = async {
            while let Some(result) = tasks.join_next().await {
                if result.is_err() {
                    tracing::error!("greeting worker stopped unexpectedly");
                }
            }
        };
        if timeout(Duration::from_secs(5), drain).await.is_err() {
            tracing::warn!("greeting shutdown deadline reached");
            tasks.shutdown().await;
        }
    }
}

#[derive(Default)]
struct Recent(HashMap<(ServerId, MatadorId), (Kind, Instant)>);

impl Recent {
    fn accept(&mut self, job: &Job) -> bool {
        let key = (job.member.server_id.clone(), job.member.user_id.clone());
        if self.0.get(&key).is_some_and(|(kind, time)| {
            *kind == job.kind && job.arrived.duration_since(*time) < WINDOW
        }) {
            return false;
        }
        if self.0.len() >= MAX_RECENT {
            self.0
                .retain(|_, (_, time)| job.arrived.duration_since(*time) < WINDOW);
            if self.0.len() >= MAX_RECENT && !self.0.contains_key(&key) {
                tracing::warn!("greeting duplicate window full; event dropped");
                return false;
            }
        }
        self.0.insert(key, (job.kind, job.arrived));
        true
    }
}
