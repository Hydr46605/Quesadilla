use std::time::Duration;

use tokio::sync::mpsc;
use tokio::time::{MissedTickBehavior, interval};
use torero::events::GatewayEvent;
use torero::runtime::RuntimeMetrics;
use torero::{Bot, CacheStatus, GatewayShard, ServerCache};

use crate::config::RuntimeSettings;

#[cfg(test)]
mod tests;

pub(super) struct Diagnostics {
    metrics: RuntimeMetrics,
    cache: Option<ServerCache>,
    shard: Option<GatewayShard>,
}

impl Diagnostics {
    pub(super) fn new(settings: RuntimeSettings, shard: Option<GatewayShard>) -> Self {
        Self {
            metrics: RuntimeMetrics::default(),
            cache: settings.cache_entries().map(ServerCache::with_limit),
            shard,
        }
    }

    pub(super) fn attach(&self, bot: Bot) -> (Bot, mpsc::Receiver<GatewayEvent>) {
        let (events, receiver) = mpsc::channel(1);
        // READY and interactions always pass. Torero maintains its cache before filtering.
        let mut bot = bot
            .with_metrics(self.metrics.clone())
            .with_activity_filter(|_| false)
            .with_events(events);
        if let Some(cache) = &self.cache {
            bot = bot.with_server_cache(cache.clone());
        }
        (bot, receiver)
    }

    pub(super) async fn observe(&self, mut events: mpsc::Receiver<GatewayEvent>) {
        let mut timer = interval(Duration::from_secs(60));
        timer.set_missed_tick_behavior(MissedTickBehavior::Skip);
        timer.tick().await;
        loop {
            tokio::select! {
                event = events.recv() => match event {
                    Some(GatewayEvent::Ready(ready)) => {
                        tracing::info!(shard = ?self.shard, server_count = ready.server_ids().len(), "gateway is ready");
                        self.report_cache();
                    }
                    Some(_) => {}
                    None => return,
                },
                _ = timer.tick() => {
                    self.report_cache();
                    self.report(false);
                }
            }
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
