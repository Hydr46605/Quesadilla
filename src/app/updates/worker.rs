//! Bounded release-update worker. Channel markers are evidence only when the
//! message is authored by this bot; after any uncertain write the next scan is
//! what makes the operation idempotent rather than a blind retry.

use std::collections::HashSet;
use std::sync::Weak;
use std::time::Duration;

use torero::messages::MessagePage;

use super::github::{self, Download};
use super::store::Store;
use super::{
    CURRENT_INTERVAL_SECONDS, RETRY_INTERVAL_SECONDS, Release, SYNC_INTERVAL_SECONDS,
    UpdateChannel, Updates,
};
use crate::app::session;

const LEASE_SECONDS: i64 = 120;

pub(super) fn start(updates: Weak<Updates>) {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(30));
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tick.tick().await;
            let Some(updates) = updates.upgrade() else {
                break;
            };
            if let Err(error) = updates.sweep().await {
                tracing::warn!(%error, "update channel sweep unavailable");
            }
        }
    });
}

enum Scan {
    Ready(Vec<(String, String)>),
    Unavailable,
}

impl Updates {
    pub(super) async fn sweep(&self) -> sqlx::Result<()> {
        let now = session::now();
        let store = Store(self.pool.clone());
        let due = store.due(now, 4).await?;
        if due.is_empty() {
            return Ok(());
        }
        let catalog = self.catalog(now).await?;
        for update in due {
            let item = self.process_due(update, catalog.as_deref());
            if tokio::time::timeout(Duration::from_secs(20), item)
                .await
                .is_err()
            {
                tracing::warn!("update channel work item timed out");
            }
        }
        Ok(())
    }

    /// Refresh the shared catalog at most once an hour. A failed refresh falls
    /// back to the last complete payload; without any complete payload the
    /// caller defers rather than inventing release state.
    async fn catalog(&self, now: i64) -> sqlx::Result<Option<Vec<Release>>> {
        let store = Store(self.pool.clone());
        let cached = store.catalog().await?;
        let fresh = cached
            .as_ref()
            .is_some_and(|(_, _, fetched_at)| now - fetched_at < 3600);
        if fresh && let Some((_, payload, _)) = &cached {
            return Ok(github::parse_catalog(payload).ok());
        }
        let etag = cached.as_ref().and_then(|(etag, _, _)| etag.as_deref());
        match self.github.download(etag).await {
            Download::Fresh { etag, payload } => {
                store.save_catalog(etag.as_deref(), &payload, now).await?;
                Ok(github::parse_catalog(&payload).ok())
            }
            Download::Unmodified => {
                if let Some((etag, payload, _)) = cached {
                    store.save_catalog(etag.as_deref(), &payload, now).await?;
                    Ok(github::parse_catalog(&payload).ok())
                } else {
                    Ok(None)
                }
            }
            Download::Unavailable => Ok(cached
                .as_ref()
                .and_then(|(_, payload, _)| github::parse_catalog(payload).ok())),
        }
    }

    async fn process_due(&self, update: UpdateChannel, catalog: Option<&[Release]>) {
        if let Err(error) = self.process_inner(update, catalog).await {
            tracing::warn!(%error, "update channel processing failed");
        }
    }

    async fn defer_without_send(&self, update: &UpdateChannel, now: i64) -> sqlx::Result<()> {
        let store = Store(self.pool.clone());
        let lease = format!("{}:{}:defer:{now}", update.server, update.revision);
        if store
            .lease(update, &lease, now + LEASE_SECONDS, now)
            .await?
        {
            store
                .finish(update, &lease, now + RETRY_INTERVAL_SECONDS, now)
                .await?;
        }
        Ok(())
    }

    async fn process_inner(
        &self,
        update: UpdateChannel,
        catalog: Option<&[Release]>,
    ) -> sqlx::Result<()> {
        let now = session::now();
        let Some(releases) = catalog else {
            return self.defer_without_send(&update, now).await;
        };
        if !self.settings.admins.serves(&update.server) {
            return Ok(());
        }
        let store = Store(self.pool.clone());
        let lease = format!("{}:{}:{now}", update.server, update.revision);
        if !store
            .lease(&update, &lease, now + LEASE_SECONDS, now)
            .await?
        {
            return Ok(());
        }
        let Some(snapshot) = self.settings.admins.directory.server(&update.server) else {
            store
                .finish(&update, &lease, now + RETRY_INTERVAL_SECONDS, now)
                .await?;
            return Ok(());
        };
        let valid_owner = snapshot.owner_id() == Some(&update.owner);
        let valid_channel = snapshot.text_channels().contains_key(&update.channel);
        if !valid_owner || !valid_channel {
            store.disable_after_refusal(&update, &lease, now).await?;
            return Ok(());
        }

        let scan = self.scan_markers(&update).await;
        let Scan::Ready(markers) = scan else {
            store
                .finish(&update, &lease, now + RETRY_INTERVAL_SECONDS, now)
                .await?;
            return Ok(());
        };
        for (tag, message) in &markers {
            store
                .remember_post(&update.server, tag, Some(message), now)
                .await?;
        }
        let posted = store
            .posted_tags(&update.server)
            .await?
            .into_iter()
            .collect::<HashSet<_>>();
        let missing = releases
            .iter()
            .filter(|release| !posted.contains(&release.tag))
            .collect::<Vec<_>>();
        if missing.is_empty() {
            store
                .finish(&update, &lease, now + CURRENT_INTERVAL_SECONDS, now)
                .await?;
            return Ok(());
        }

        let latest_posted = store.latest_posted_at(&update.server).await?.unwrap_or(0);
        let earliest = latest_posted + SYNC_INTERVAL_SECONDS;
        if now < earliest {
            store.finish(&update, &lease, earliest, now).await?;
            return Ok(());
        }

        let release = (*missing[0]).clone();
        let payload = match github::release_payload(&release) {
            Ok(payload) => payload,
            Err(_) => {
                store
                    .finish(&update, &lease, now + RETRY_INTERVAL_SECONDS, now)
                    .await?;
                return Ok(());
            }
        };
        let sent = tokio::time::timeout(
            Duration::from_secs(5),
            self.client.channel(&update.channel).send(&payload),
        )
        .await;
        match sent {
            Ok(Ok(receipt)) => {
                store
                    .remember_post(
                        &update.server,
                        &release.tag,
                        receipt.as_ref().map(|message| message.id.as_str()),
                        now,
                    )
                    .await?;
                let next = if missing.len() == 1 {
                    now + CURRENT_INTERVAL_SECONDS
                } else {
                    now + SYNC_INTERVAL_SECONDS
                };
                store.finish(&update, &lease, next, now).await?;
            }
            Ok(Err(torero::Error::MatadorApi {
                status: 403 | 404, ..
            })) => {
                store.disable_after_refusal(&update, &lease, now).await?;
            }
            _ => {
                // Even when the API call may have succeeded, no blind retry is
                // needed: the next run scans the channel marker before sending.
                store
                    .finish(&update, &lease, now + RETRY_INTERVAL_SECONDS, now)
                    .await?;
            }
        }
        Ok(())
    }

    /// Scan at most the newest two pages. Wrong-channel evidence makes the
    /// scan unusable; missing content or non-bot authorship simply is not
    /// evidence and can never suppress a release.
    async fn scan_markers(&self, update: &UpdateChannel) -> Scan {
        let Some(bot) = self.settings.admins.directory.bot_id() else {
            return Scan::Unavailable;
        };
        let first = match self
            .client
            .messages(&update.channel, MessagePage::Latest)
            .await
        {
            Ok(messages) => messages,
            Err(_) => return Scan::Unavailable,
        };
        if first
            .iter()
            .any(|message| message.channel_id != update.channel)
        {
            return Scan::Unavailable;
        }
        let mut all = first.clone();
        if let Some(oldest) = first
            .iter()
            .filter_map(|message| message.id.as_str().parse::<u64>().ok())
            .min()
            .and_then(|id| torero::ids::MatadorId::parse(&id.to_string()).ok())
        {
            match self
                .client
                .messages(&update.channel, MessagePage::Before(oldest))
                .await
            {
                Ok(second) => {
                    if second
                        .iter()
                        .any(|message| message.channel_id != update.channel)
                    {
                        return Scan::Unavailable;
                    }
                    all.extend(second);
                }
                Err(_) => return Scan::Unavailable,
            }
        }
        let mut unique = HashSet::new();
        let mut markers = Vec::new();
        for message in all {
            let bot_authored = message
                .author
                .as_ref()
                .is_some_and(|author| author.id == bot);
            if !bot_authored {
                continue;
            }
            let Some(content) = message.content.as_deref() else {
                continue;
            };
            if let Some(tag) = github::marker_tag(content)
                && unique.insert(tag.clone())
            {
                markers.push((tag, message.id.as_str().to_owned()));
            }
        }
        Scan::Ready(markers)
    }
}
