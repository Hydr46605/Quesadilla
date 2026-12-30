use sqlx::AnyPool;
use torero::ids::{MatadorId, ServerId};

use super::{Mention, Post, PostState};

const LIST: &str = "SELECT server_id,post_id,channel_id,owner_id,title,body,picture,color,mention,mention_role,interval_seconds,state,next_at,lease_id,lease_until,last_posted_at,last_message_id,revision FROM recurring_posts WHERE server_id=$1 ORDER BY created_at,post_id LIMIT 50";
const GET: &str = "SELECT server_id,post_id,channel_id,owner_id,title,body,picture,color,mention,mention_role,interval_seconds,state,next_at,lease_id,lease_until,last_posted_at,last_message_id,revision FROM recurring_posts WHERE server_id=$1 AND post_id=$2";
const DUE: &str = "SELECT server_id,post_id,channel_id,owner_id,title,body,picture,color,mention,mention_role,interval_seconds,state,next_at,lease_id,lease_until,last_posted_at,last_message_id,revision FROM recurring_posts WHERE state='active' AND next_at<=$1 AND (lease_until IS NULL OR lease_until<=$1) ORDER BY next_at,server_id,post_id LIMIT $2";

fn decode(row: sqlx::any::AnyRow) -> sqlx::Result<Post> {
    use sqlx::Row;

    let server: String = row.try_get("server_id")?;
    let channel: String = row.try_get("channel_id")?;
    let owner: String = row.try_get("owner_id")?;
    let mention: String = row.try_get("mention")?;
    let mention_role: Option<String> = row.try_get("mention_role")?;
    let invalid = || sqlx::Error::Protocol("invalid recurring post row".into());
    Ok(Post {
        server: ServerId::parse(&server).map_err(|_| invalid())?,
        id: row.try_get("post_id")?,
        channel: MatadorId::parse(&channel).map_err(|_| invalid())?,
        owner: MatadorId::parse(&owner).map_err(|_| invalid())?,
        title: row.try_get("title")?,
        body: row.try_get("body")?,
        picture: row.try_get("picture")?,
        color: row.try_get("color")?,
        mention: Mention::parse(&mention, mention_role.as_deref())?,
        interval_seconds: row.try_get("interval_seconds")?,
        state: PostState::parse(row.try_get("state")?)?,
        next_at: row.try_get("next_at")?,
        lease_id: row.try_get("lease_id")?,
        lease_until: row.try_get("lease_until")?,
        last_posted_at: row.try_get("last_posted_at")?,
        last_message_id: row.try_get("last_message_id")?,
        revision: row.try_get("revision")?,
    })
}

pub(super) struct Store(pub(super) AnyPool);

impl Store {
    pub(super) async fn list(&self, server: &ServerId) -> sqlx::Result<Vec<Post>> {
        let rows = sqlx::query(LIST)
            .bind(server.as_str())
            .fetch_all(&self.0)
            .await?;
        rows.into_iter().map(decode).collect()
    }

    pub(super) async fn get(&self, server: &ServerId, post: &str) -> sqlx::Result<Option<Post>> {
        let row = sqlx::query(GET)
            .bind(server.as_str())
            .bind(post)
            .fetch_optional(&self.0)
            .await?;
        row.map(decode).transpose()
    }

    pub(super) async fn active_counts(
        &self,
        server: &ServerId,
        channel: &MatadorId,
    ) -> sqlx::Result<(usize, usize)> {
        let row = sqlx::query_as::<_, (i64, i64)>(
            "SELECT (SELECT COUNT(*) FROM recurring_posts WHERE server_id=$1 AND state='active'),
                    (SELECT COUNT(*) FROM recurring_posts WHERE server_id=$1 AND channel_id=$2 AND state='active')",
        )
        .bind(server.as_str())
        .bind(channel.as_str())
        .fetch_one(&self.0)
        .await?;
        Ok((row.0 as usize, row.1 as usize))
    }

    pub(super) async fn create(&self, post: &Post, now: i64) -> sqlx::Result<bool> {
        let result = sqlx::query(
            "INSERT INTO recurring_posts(server_id,post_id,channel_id,owner_id,title,body,picture,color,mention,mention_role,interval_seconds,state,next_at,revision,created_at,updated_at)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,'active',$12,1,$13,$13)
             ON CONFLICT (server_id,post_id) DO NOTHING",
        )
        .bind(post.server.as_str())
        .bind(&post.id)
        .bind(post.channel.as_str())
        .bind(post.owner.as_str())
        .bind(&post.title)
        .bind(&post.body)
        .bind(post.picture.as_deref())
        .bind(post.color.as_deref())
        .bind(post.mention.key())
        .bind(post.mention.role().map(MatadorId::as_str))
        .bind(post.interval_seconds)
        .bind(post.next_at)
        .bind(now)
        .execute(&self.0)
        .await?;
        Ok(result.rows_affected() == 1)
    }

    pub(super) async fn replace(&self, post: &Post, now: i64) -> sqlx::Result<bool> {
        let result = sqlx::query(
            "UPDATE recurring_posts SET channel_id=$3,title=$4,body=$5,picture=$6,color=$7,mention=$8,mention_role=$9,interval_seconds=$10,next_at=$11,lease_id=NULL,lease_until=NULL,revision=revision+1,updated_at=$12
             WHERE server_id=$1 AND post_id=$2 AND revision=$13",
        )
        .bind(post.server.as_str())
        .bind(&post.id)
        .bind(post.channel.as_str())
        .bind(&post.title)
        .bind(&post.body)
        .bind(post.picture.as_deref())
        .bind(post.color.as_deref())
        .bind(post.mention.key())
        .bind(post.mention.role().map(MatadorId::as_str))
        .bind(post.interval_seconds)
        .bind(post.next_at)
        .bind(now)
        .bind(post.revision)
        .execute(&self.0)
        .await?;
        Ok(result.rows_affected() == 1)
    }

    pub(super) async fn set_state(
        &self,
        server: &ServerId,
        post: &str,
        revision: i64,
        state: PostState,
        next_at: Option<i64>,
        now: i64,
    ) -> sqlx::Result<bool> {
        let result = sqlx::query(
            "UPDATE recurring_posts SET state=$4,next_at=COALESCE($5,next_at),lease_id=NULL,lease_until=NULL,revision=revision+1,updated_at=$6
             WHERE server_id=$1 AND post_id=$2 AND revision=$3",
        )
        .bind(server.as_str())
        .bind(post)
        .bind(revision)
        .bind(state.key())
        .bind(next_at)
        .bind(now)
        .execute(&self.0)
        .await?;
        Ok(result.rows_affected() == 1)
    }

    pub(super) async fn delete(
        &self,
        server: &ServerId,
        post: &str,
        revision: i64,
    ) -> sqlx::Result<bool> {
        let result = sqlx::query(
            "DELETE FROM recurring_posts WHERE server_id=$1 AND post_id=$2 AND revision=$3",
        )
        .bind(server.as_str())
        .bind(post)
        .bind(revision)
        .execute(&self.0)
        .await?;
        Ok(result.rows_affected() == 1)
    }

    /// Due active rows. An expired lease is evidence of interruption and is
    /// surfaced to the worker rather than being retried directly.
    pub(super) async fn due(&self, now: i64, limit: i64) -> sqlx::Result<Vec<Post>> {
        let rows = sqlx::query(DUE)
            .bind(now)
            .bind(limit)
            .fetch_all(&self.0)
            .await?;
        rows.into_iter().map(decode).collect()
    }

    pub(super) async fn lease(
        &self,
        post: &Post,
        lease: &str,
        until: i64,
        now: i64,
    ) -> sqlx::Result<bool> {
        let result = sqlx::query(
            "UPDATE recurring_posts SET lease_id=$4,lease_until=$5
             WHERE server_id=$1 AND post_id=$2 AND revision=$3 AND state='active' AND next_at<=$6 AND (lease_until IS NULL OR lease_until<=$6)",
        )
        .bind(post.server.as_str())
        .bind(&post.id)
        .bind(post.revision)
        .bind(lease)
        .bind(until)
        .bind(now)
        .execute(&self.0)
        .await?;
        Ok(result.rows_affected() == 1)
    }

    pub(super) async fn complete(
        &self,
        post: &Post,
        lease: &str,
        message: Option<&str>,
        now: i64,
    ) -> sqlx::Result<bool> {
        let result = sqlx::query(
            "UPDATE recurring_posts SET next_at=$4,last_posted_at=$6,last_message_id=$5,lease_id=NULL,lease_until=NULL,revision=revision+1,updated_at=$6
             WHERE server_id=$1 AND post_id=$2 AND lease_id=$3 AND state='active'",
        )
        .bind(post.server.as_str())
        .bind(&post.id)
        .bind(lease)
        .bind(now + post.interval_seconds)
        .bind(message)
        .bind(now)
        .execute(&self.0)
        .await?;
        Ok(result.rows_affected() == 1)
    }

    pub(super) async fn finish_failed(
        &self,
        post: &Post,
        lease: &str,
        state: PostState,
        now: i64,
    ) -> sqlx::Result<bool> {
        let result = sqlx::query(
            "UPDATE recurring_posts SET state=$4,lease_id=NULL,lease_until=NULL,revision=revision+1,updated_at=$5
             WHERE server_id=$1 AND post_id=$2 AND lease_id=$3 AND state='active'",
        )
        .bind(post.server.as_str())
        .bind(&post.id)
        .bind(lease)
        .bind(state.key())
        .bind(now)
        .execute(&self.0)
        .await?;
        Ok(result.rows_affected() == 1)
    }

    pub(super) async fn defer(
        &self,
        post: &Post,
        lease: &str,
        next_at: i64,
        now: i64,
    ) -> sqlx::Result<bool> {
        let result = sqlx::query(
            "UPDATE recurring_posts SET next_at=$4,lease_id=NULL,lease_until=NULL,updated_at=$5
             WHERE server_id=$1 AND post_id=$2 AND lease_id=$3 AND state='active'",
        )
        .bind(post.server.as_str())
        .bind(&post.id)
        .bind(lease)
        .bind(next_at)
        .bind(now)
        .execute(&self.0)
        .await?;
        Ok(result.rows_affected() == 1)
    }

    pub(super) async fn expire_interrupted(&self, now: i64) -> sqlx::Result<u64> {
        let result = sqlx::query(
            "UPDATE recurring_posts SET state='uncertain',lease_id=NULL,lease_until=NULL,revision=revision+1,updated_at=$1
             WHERE state='active' AND lease_until IS NOT NULL AND lease_until<=$1",
        )
        .bind(now)
        .execute(&self.0)
        .await?;
        Ok(result.rows_affected())
    }
}
