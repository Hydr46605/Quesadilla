use std::time::Duration;

use tokio::sync::mpsc;
use tokio::time::{MissedTickBehavior, interval};
use torero::events::GatewayEvent;
use torero::runtime::RuntimeMetrics;
use torero::{Bot, CacheStatus, Client, GatewayShard, ServerCache};

use crate::app::greetings::Delivery;
use crate::config::RuntimeSettings;

#[cfg(test)]
mod tests;

pub(super) struct Diagnostics {
    metrics: RuntimeMetrics,
    cache: Option<ServerCache>,
    shard: Option<GatewayShard>,
}

impl Diagnostics {
    pub(super) fn directory(&mut self) -> ServerCache {
        self.cache.get_or_insert_with(ServerCache::default).clone()
    }

    pub(super) fn use_directory(&mut self, directory: ServerCache) {
        self.cache = Some(directory);
    }

    pub(super) fn new(settings: RuntimeSettings, shard: Option<GatewayShard>) -> Self {
        Self {
            metrics: RuntimeMetrics::default(),
            cache: settings.cache_entries().map(ServerCache::with_limit),
            shard,
        }
    }

    pub(super) fn attach(&self, bot: Bot, greetings: bool) -> (Bot, mpsc::Receiver<GatewayEvent>) {
        let (events, receiver) = mpsc::channel(if greetings { 128 } else { 1 });
        // READY and interactions always pass. Torero maintains its cache before filtering.
        let mut bot = bot
            .with_metrics(self.metrics.clone())
            .with_activity_filter(if greetings {
                |name| matches!(name, "MEMBER_JOIN" | "MEMBER_LEAVE")
            } else {
                |_| false
            })
            .with_events(events);
        if let Some(cache) = &self.cache {
            bot = bot.with_server_cache(cache.clone());
        }
        (bot, receiver)
    }

    pub(super) async fn observe(
        &self,
        mut events: mpsc::Receiver<GatewayEvent>,
        greetings: Option<Delivery>,
        client: Client,
    ) {
        let mut timer = interval(Duration::from_secs(60));
        timer.set_missed_tick_behavior(MissedTickBehavior::Skip);
        timer.tick().await;
        let mut workers = greetings.map(|delivery| delivery.start(client));
        loop {
            tokio::select! {
                event = events.recv() => match event {
                    Some(GatewayEvent::Ready(ready)) => {
                        tracing::info!(shard = ?self.shard, server_count = ready.server_ids().len(), "gateway is ready");
                        if let Some(group) = &mut workers {
                            group.set_bot(ready.bot_id().cloned());
                        }
                        self.report_cache();
                    }
                    Some(event) => {
                        if let Some(group) = &mut workers {
                            group.submit(event);
                        }
                    }
                    None => break,
                },
                _ = timer.tick() => {
                    self.report_cache();
                    self.report(false);
                }
            }
        }
        if let Some(group) = workers {
            group.finish().await;
        }
    }

    fn report_cache(&self) {
        let Some(cache) = &self.cache else { return };
        let usage = cache.usage();
        if usage.status == CacheStatus::Ready {
            tracing::info!(shard = ?self.shard, servers = usage.servers, entries = usage.entries,
                limit = usage.limit, "server cache");
        } else {
            tracing::warn!(shard = ?self.shard, status = ?usage.status, "server cache unavailable");
        }
    }

    pub(super) fn report(&self, stopped: bool) {
        let m = self.metrics.snapshot();
        tracing::info!(
            shard = ?self.shard, stopped,
            accepted = m.accepted, rejected = m.rejected, expired = m.expired,
            answered = m.answered, answer_errors = m.answer_errors, unmatched = m.unmatched,
            handler_errors = m.handler_errors, panics = m.panics,
            observer_full = m.observer_full, observer_closed = m.observer_closed,
            "interaction totals"
        );
    }
}
