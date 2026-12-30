use sqlx::AnyPool;
use torero::ids::{MatadorId, ServerId};

use super::UpdateChannel;

pub(super) struct Store(pub(super) AnyPool);

fn decode(row: sqlx::any::AnyRow) -> sqlx::Result<UpdateChannel> {
    use sqlx::Row;

    let server: String = row.try_get("server_id")?;
    let channel: String = row.try_get("channel_id")?;
    let owner: String = row.try_get("owner_id")?;
    let invalid = || sqlx::Error::Protocol("invalid update channel row".into());
    Ok(UpdateChannel {
        server: ServerId::parse(&server).map_err(|_| invalid())?,
        channel: MatadorId::parse(&channel).map_err(|_| invalid())?,
        owner: MatadorId::parse(&owner).map_err(|_| invalid())?,
        enabled: row.try_get::<i64, _>("enabled")? == 1,
        revision: row.try_get("revision")?,
        next_at: row.try_get("next_at")?,
        lease_id: row.try_get("lease_id")?,
        lease_until: row.try_get("lease_until")?,
    })
}

impl Store {
    pub(super) async fn get(&self, server: &ServerId) -> sqlx::Result<Option<UpdateChannel>> {
        let row = sqlx::query(
            "SELECT server_id,channel_id,owner_id,enabled,revision,next_at,lease_id,lease_until FROM update_channels WHERE server_id=$1",
        )
        .bind(server.as_str())
        .fetch_optional(&self.0)
        .await?;
        row.map(decode).transpose()
    }

    /// Insert or replace the configured destination. Updates carry the caller's
    /// revision; first inserts use zero as the compare-and-set witness.
    pub(super) async fn configure(&self, update: &UpdateChannel, now: i64) -> sqlx::Result<bool> {
        let result = if update.revision == 0 {
            sqlx::query(
                "INSERT INTO update_channels(server_id,channel_id,owner_id,enabled,revision,next_at,created_at,updated_at)
                 VALUES ($1,$2,$3,1,1,$4,$5,$5) ON CONFLICT(server_id) DO NOTHING",
            )
            .bind(update.server.as_str())
            .bind(update.channel.as_str())
            .bind(update.owner.as_str())
            .bind(now)
            .bind(now)
            .execute(&self.0)
            .await?
        } else {
            sqlx::query(
                "UPDATE update_channels SET channel_id=$2,owner_id=$3,enabled=1,revision=revision+1,next_at=$4,lease_id=NULL,lease_until=NULL,updated_at=$5
                 WHERE server_id=$1 AND revision=$6",
            )
            .bind(update.server.as_str())
            .bind(update.channel.as_str())
            .bind(update.owner.as_str())
            .bind(now)
            .bind(now)
            .bind(update.revision)
            .execute(&self.0)
            .await?
        };
        Ok(result.rows_affected() == 1)
    }

    pub(super) async fn set_enabled(
        &self,
        server: &ServerId,
        revision: i64,
        enabled: bool,
        now: i64,
    ) -> sqlx::Result<bool> {
        let result = sqlx::query(
            "UPDATE update_channels SET enabled=$3,next_at=CASE WHEN $3=1 THEN $4 ELSE next_at END,lease_id=NULL,lease_until=NULL,revision=revision+1,updated_at=$4
             WHERE server_id=$1 AND revision=$2",
        )
        .bind(server.as_str())
        .bind(revision)
        .bind(i64::from(enabled))
        .bind(now)
        .execute(&self.0)
        .await?;
        Ok(result.rows_affected() == 1)
    }

    pub(super) async fn check_now(
        &self,
        server: &ServerId,
        revision: i64,
        now: i64,
    ) -> sqlx::Result<bool> {
        let result = sqlx::query(
            "UPDATE update_channels SET next_at=$3,lease_id=NULL,lease_until=NULL,revision=revision+1,updated_at=$3
             WHERE server_id=$1 AND revision=$2 AND enabled=1",
        )
        .bind(server.as_str())
        .bind(revision)
        .bind(now)
        .execute(&self.0)
        .await?;
        Ok(result.rows_affected() == 1)
    }

    /// Expired leases remain retryable here because every send is preceded by
    /// a fresh marker scan and every marker is reconciled into `update_posts`.
    pub(super) async fn due(&self, now: i64, limit: i64) -> sqlx::Result<Vec<UpdateChannel>> {
        let rows = sqlx::query(
            "SELECT server_id,channel_id,owner_id,enabled,revision,next_at,lease_id,lease_until FROM update_channels
             WHERE enabled=1 AND next_at<=$1 AND (lease_until IS NULL OR lease_until<=$1)
             ORDER BY next_at,server_id LIMIT $2",
        )
        .bind(now)
        .bind(limit)
        .fetch_all(&self.0)
        .await?;
        rows.into_iter().map(decode).collect()
    }

    pub(super) async fn lease(
        &self,
        update: &UpdateChannel,
        lease: &str,
        until: i64,
        now: i64,
    ) -> sqlx::Result<bool> {
        let result = sqlx::query(
            "UPDATE update_channels SET lease_id=$3,lease_until=$4
             WHERE server_id=$1 AND revision=$2 AND enabled=1 AND next_at<=$5 AND (lease_until IS NULL OR lease_until<=$5)",
        )
        .bind(update.server.as_str())
        .bind(update.revision)
        .bind(lease)
        .bind(until)
        .bind(now)
        .execute(&self.0)
        .await?;
        Ok(result.rows_affected() == 1)
    }

    pub(super) async fn finish(
        &self,
        update: &UpdateChannel,
        lease: &str,
        next_at: i64,
        now: i64,
    ) -> sqlx::Result<bool> {
        let result = sqlx::query(
            "UPDATE update_channels SET next_at=$3,lease_id=NULL,lease_until=NULL,revision=revision+1,updated_at=$4
             WHERE server_id=$1 AND lease_id=$2 AND enabled=1",
        )
        .bind(update.server.as_str())
        .bind(lease)
        .bind(next_at)
        .bind(now)
        .execute(&self.0)
        .await?;
        Ok(result.rows_affected() == 1)
    }

    pub(super) async fn disable_after_refusal(
        &self,
        update: &UpdateChannel,
        lease: &str,
        now: i64,
    ) -> sqlx::Result<bool> {
        let result = sqlx::query(
            "UPDATE update_channels SET enabled=0,lease_id=NULL,lease_until=NULL,revision=revision+1,updated_at=$3
             WHERE server_id=$1 AND lease_id=$2",
        )
        .bind(update.server.as_str())
        .bind(lease)
        .bind(now)
        .execute(&self.0)
        .await?;
        Ok(result.rows_affected() == 1)
    }

    pub(super) async fn remember_post(
        &self,
        server: &ServerId,
        tag: &str,
        message: Option<&str>,
        now: i64,
    ) -> sqlx::Result<()> {
        sqlx::query(
            "INSERT INTO update_posts(server_id,tag,message_id,posted_at) VALUES ($1,$2,$3,$4)
             ON CONFLICT(server_id,tag) DO NOTHING",
        )
        .bind(server.as_str())
        .bind(tag)
        .bind(message)
        .bind(now)
        .execute(&self.0)
        .await?;
        Ok(())
    }

    pub(super) async fn posted_tags(&self, server: &ServerId) -> sqlx::Result<Vec<String>> {
        sqlx::query_scalar("SELECT tag FROM update_posts WHERE server_id=$1")
            .bind(server.as_str())
            .fetch_all(&self.0)
            .await
    }

    pub(super) async fn latest_posted_at(&self, server: &ServerId) -> sqlx::Result<Option<i64>> {
        sqlx::query_scalar("SELECT MAX(posted_at) FROM update_posts WHERE server_id=$1")
            .bind(server.as_str())
            .fetch_one(&self.0)
            .await
    }

    pub(super) async fn catalog(&self) -> sqlx::Result<Option<(Option<String>, String, i64)>> {
        sqlx::query_as::<_, (Option<String>, String, i64)>(
            "SELECT etag,payload,fetched_at FROM update_catalog WHERE id=1",
        )
        .fetch_optional(&self.0)
        .await
    }

    pub(super) async fn save_catalog(
        &self,
        etag: Option<&str>,
        payload: &str,
        now: i64,
    ) -> sqlx::Result<()> {
        sqlx::query(
            "INSERT INTO update_catalog(id,etag,payload,fetched_at) VALUES (1,$1,$2,$3)
             ON CONFLICT(id) DO UPDATE SET etag=excluded.etag,payload=excluded.payload,fetched_at=excluded.fetched_at",
        )
        .bind(etag)
        .bind(payload)
        .bind(now)
        .execute(&self.0)
        .await?;
        Ok(())
    }
}
