use std::time::Duration;

use sqlx::AnyPool;
use sqlx::any::AnyPoolOptions;
use torero::ids::{MatadorId, ServerId};

use super::{Greeting, Kind, Theme};
use crate::app::language::{Language, Languages};
use crate::config::artwork;
use crate::error::{QuesadillaError, Result};

#[derive(Clone)]
pub(in crate::app) struct Store(AnyPool);

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct ClearPolicy {
    pub enabled: bool,
    revision: i64,
}

impl Store {
    pub async fn clear_policy(&self, server: &ServerId) -> Result<ClearPolicy> {
        let row = sqlx::query_as::<_, (i64, i64)>(
            "SELECT clear_enabled, revision FROM server_utility WHERE server_id=$1",
        )
        .bind(server.as_str())
        .fetch_optional(&self.0)
        .await
        .map_err(|_| QuesadillaError::ServerSettings)?;
        Ok(row
            .map(|(enabled, revision)| ClearPolicy {
                enabled: enabled == 1,
                revision,
            })
            .unwrap_or_default())
    }

    pub async fn toggle_clear(&self, server: &ServerId, previous: ClearPolicy) -> Result<bool> {
        let result=if previous.revision==0 {
            sqlx::query("INSERT INTO server_utility (server_id,clear_enabled,revision) VALUES ($1,1,1) ON CONFLICT (server_id) DO NOTHING")
                .bind(server.as_str()).execute(&self.0).await
        }else{
            sqlx::query("UPDATE server_utility SET clear_enabled=$1, revision=revision+1 WHERE server_id=$2 AND revision=$3")
                .bind(i64::from(!previous.enabled)).bind(server.as_str()).bind(previous.revision).execute(&self.0).await
        }.map_err(|_|QuesadillaError::ServerSettings)?;
        Ok(result.rows_affected() == 1)
    }

    pub fn attach_languages(&self, languages: &Languages) {
        languages.attach(self.0.clone());
    }

    pub async fn set_language(
        &self,
        server: &ServerId,
        from: Language,
        to: Language,
    ) -> Result<bool> {
        let result = sqlx::query(
            "INSERT INTO server_language (server_id, language) VALUES ($1, $2)
             ON CONFLICT (server_id) DO UPDATE SET language = excluded.language
             WHERE server_language.language = $3",
        )
        .bind(server.as_str())
        .bind(to.code())
        .bind(from.code())
        .execute(&self.0)
        .await
        .map_err(|_| QuesadillaError::ServerSettings)?;
        Ok(result.rows_affected() == 1)
    }

    pub async fn icon_state(&self, server: &ServerId, name: &str) -> Result<Option<String>> {
        sqlx::query_scalar("SELECT state FROM server_icons WHERE server_id = $1 AND name = $2")
            .bind(server.as_str())
            .bind(name)
            .fetch_optional(&self.0)
            .await
            .map_err(|_| QuesadillaError::ServerSettings)
    }

    // A timeout after POST is ambiguous. Only a definite refusal permits a new attempt.
    pub async fn claim_icon(&self, server: &ServerId, name: &str) -> Result<bool> {
        let result = sqlx::query(
            "INSERT INTO server_icons (server_id, name, state)
            VALUES ($1, $2, 'pending') ON CONFLICT (server_id, name)
            DO UPDATE SET state = 'pending' WHERE server_icons.state = 'refused'",
        )
        .bind(server.as_str())
        .bind(name)
        .execute(&self.0)
        .await
        .map_err(|_| QuesadillaError::ServerSettings)?;
        Ok(result.rows_affected() == 1)
    }

    pub async fn finish_icon(&self, server: &ServerId, name: &str, added: bool) -> Result<()> {
        sqlx::query(
            "UPDATE server_icons SET state = $1
            WHERE server_id = $2 AND name = $3 AND state = 'pending'",
        )
        .bind(if added { "added" } else { "refused" })
        .bind(server.as_str())
        .bind(name)
        .execute(&self.0)
        .await
        .map_err(|_| QuesadillaError::ServerSettings)?;
        Ok(())
    }

    pub async fn open(url: &str) -> Result<Self> {
        sqlx::any::install_default_drivers();
        let pool = AnyPoolOptions::new()
            .max_connections(if url.starts_with("sqlite:") { 1 } else { 4 })
            .acquire_timeout(Duration::from_secs(3))
            .connect(url)
            .await
            .map_err(|_| QuesadillaError::ServerSettings)?;
        sqlx::migrate!("./migrations")
            .run(&pool)
            .await
            .map_err(|_| QuesadillaError::ServerSettings)?;
        Ok(Self(pool))
    }

    pub(super) async fn read(&self, server: &ServerId, kind: Kind) -> Result<Option<Greeting>> {
        let row = sqlx::query_as::<_, (String, String, String, String, i64, i64, Option<String>)>(
            "SELECT channel_id, title, body, theme, enabled, revision, picture
             FROM server_greetings WHERE server_id = $1 AND kind = $2",
        )
        .bind(server.as_str())
        .bind(kind.key())
        .fetch_optional(&self.0)
        .await
        .map_err(|_| QuesadillaError::ServerSettings)?;
        let Some((channel, title, body, theme, enabled, revision, picture)) = row else {
            return Ok(None);
        };
        let channel = MatadorId::parse(&channel).map_err(|_| QuesadillaError::ServerSettings)?;
        let mut greeting = kind.preset(&channel);
        greeting
            .set_text(&title, &body)
            .map_err(|_| QuesadillaError::ServerSettings)?;
        greeting.theme = match theme.as_str() {
            "signature" => Theme::Signature,
            "mono" => Theme::Mono,
            "plain" => Theme::Plain,
            _ => return Err(QuesadillaError::ServerSettings),
        };
        greeting.enabled = enabled == 1;
        greeting.custom_picture = picture
            .map(|key| artwork::media_key(&key).ok_or(QuesadillaError::ServerSettings))
            .transpose()?;
        greeting.revision = revision;
        Ok(Some(greeting))
    }

    /// A stale panel cannot replace a newer edit, including a simultaneous first save.
    pub(super) async fn save(&self, server: &ServerId, greeting: &Greeting) -> Result<bool> {
        self.save_all(server, std::slice::from_ref(greeting)).await
    }

    pub(super) async fn save_all(&self, server: &ServerId, greetings: &[Greeting]) -> Result<bool> {
        let mut tx = self
            .0
            .begin()
            .await
            .map_err(|_| QuesadillaError::ServerSettings)?;
        for greeting in greetings {
            if !Self::write(&mut tx, server, greeting).await? {
                tx.rollback()
                    .await
                    .map_err(|_| QuesadillaError::ServerSettings)?;
                return Ok(false);
            }
        }
        tx.commit()
            .await
            .map_err(|_| QuesadillaError::ServerSettings)?;
        Ok(true)
    }

    async fn write(
        conn: &mut sqlx::AnyConnection,
        server: &ServerId,
        greeting: &Greeting,
    ) -> Result<bool> {
        let query = if greeting.revision == 0 {
            sqlx::query(
                "INSERT INTO server_greetings
                (channel_id, title, body, theme, enabled, picture, server_id, kind, revision)
                VALUES ($1, $2, $3, $4, $5, $6, $7, $8, 1)
                ON CONFLICT (server_id, kind) DO NOTHING",
            )
        } else {
            sqlx::query(
                "UPDATE server_greetings SET channel_id = $1, title = $2, body = $3,
                theme = $4, enabled = $5, picture = $6, revision = revision + 1
                WHERE server_id = $7 AND kind = $8 AND revision = $9",
            )
        };
        let mut query = query
            .bind(greeting.channel.as_str())
            .bind(&greeting.title)
            .bind(&greeting.body)
            .bind(greeting.theme.key())
            .bind(i64::from(greeting.enabled))
            .bind(greeting.custom_picture.as_deref())
            .bind(server.as_str())
            .bind(greeting.kind.key());
        if greeting.revision > 0 {
            query = query.bind(greeting.revision);
        }
        let outcome = query
            .execute(conn)
            .await
            .map_err(|_| QuesadillaError::ServerSettings)?;
        Ok(outcome.rows_affected() == 1)
    }
}
