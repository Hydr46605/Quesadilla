//! One bounded recurring-post worker for the listener. Rows are leased before
//! publication; expired leases become manual-check states instead of being
//! retried after a possibly successful send.

use std::sync::Weak;
use std::time::Duration;

use super::{Mention, Post, PostState, Recurring, store::Store};
use crate::app::session;

pub(super) fn start(recurring: Weak<Recurring>) {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(30));
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tick.tick().await;
            let Some(recurring) = recurring.upgrade() else {
                break;
            };
            if let Err(error) = recurring.sweep().await {
                tracing::warn!(%error, "recurring post sweep unavailable");
            }
        }
    });
}

impl Recurring {
    pub(super) async fn sweep(&self) -> sqlx::Result<()> {
        let now = session::now();
        let store = Store(self.pool.clone());
        store.expire_interrupted(now).await?;
        for post in store.due(now, 8).await? {
            let item = self.publish_due(post);
            if tokio::time::timeout(Duration::from_secs(15), item)
                .await
                .is_err()
            {
                tracing::warn!("recurring post work item timed out");
            }
        }
        Ok(())
    }

    async fn publish_due(&self, post: Post) {
        if let Err(error) = self.publish_inner(post).await {
            tracing::warn!(%error, "recurring post publication failed");
        }
    }

    async fn publish_inner(&self, post: Post) -> sqlx::Result<()> {
        let now = session::now();
        let store = Store(self.pool.clone());
        // Expired leased rows are never retried automatically. The sweep's
        // first step normally marks them uncertain; this guard closes the race.
        if post.lease_until.is_some() {
            return Ok(());
        }
        if !self.settings.admins.serves(&post.server) {
            return Ok(());
        }
        let lease = format!("{}:{}:{}", post.id, post.revision, now);
        if !store.lease(&post, &lease, now + 120, now).await? {
            return Ok(());
        }
        let Some(snapshot) = self.settings.admins.directory.server(&post.server) else {
            store.defer(&post, &lease, now + 300, now).await?;
            return Ok(());
        };
        let Some(owner) = snapshot.owner_id() else {
            store.defer(&post, &lease, now + 300, now).await?;
            return Ok(());
        };
        if owner != &post.owner || !snapshot.text_channels().contains_key(&post.channel) {
            store
                .finish_failed(&post, &lease, PostState::Blocked, now)
                .await?;
            return Ok(());
        }
        if let Mention::Role(role) = &post.mention
            && snapshot.role_name(role).is_none()
        {
            store
                .finish_failed(&post, &lease, PostState::Blocked, now)
                .await?;
            return Ok(());
        }
        let payload = match post.payload() {
            Ok(payload) => payload,
            Err(_) => {
                store
                    .finish_failed(&post, &lease, PostState::Blocked, now)
                    .await?;
                return Ok(());
            }
        };
        let sent = tokio::time::timeout(
            Duration::from_secs(5),
            self.client.channel(&post.channel).send(&payload),
        )
        .await;
        match sent {
            Ok(Ok(receipt)) => {
                store
                    .complete(
                        &post,
                        &lease,
                        receipt.as_ref().map(|message| message.id.as_str()),
                        now,
                    )
                    .await?;
            }
            Ok(Err(torero::Error::MatadorApi {
                status: 403 | 404, ..
            })) => {
                store
                    .finish_failed(&post, &lease, PostState::Blocked, now)
                    .await?;
            }
            _ => {
                store
                    .finish_failed(&post, &lease, PostState::Uncertain, now)
                    .await?;
            }
        }
        Ok(())
    }
}
