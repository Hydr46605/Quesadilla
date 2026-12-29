use std::time::Duration;

use sqlx::AnyPool;
use sqlx::any::AnyPoolOptions;
use torero::ids::{MatadorId, ServerId};

use super::{Greeting, Kind, Theme};
use crate::error::{QuesadillaError, Result};

#[derive(Clone)]
pub(super) struct Store(AnyPool);

impl Store {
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

    pub async fn read(&self, server: &ServerId, kind: Kind) -> Result<Option<Greeting>> {
        let row = sqlx::query_as::<_, (String, String, String, String, i64, i64)>(
            "SELECT channel_id, title, body, theme, enabled, revision
             FROM server_greetings WHERE server_id = $1 AND kind = $2",
        )
        .bind(server.as_str())
        .bind(kind.key())
        .fetch_optional(&self.0)
        .await
        .map_err(|_| QuesadillaError::ServerSettings)?;
        let Some((channel, title, body, theme, enabled, revision)) = row else {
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
        greeting.revision = revision;
        Ok(Some(greeting))
    }

    /// A stale panel cannot replace a newer edit, including a simultaneous first save.
    pub async fn save(&self, server: &ServerId, greeting: &Greeting) -> Result<bool> {
        let query = if greeting.revision == 0 {
            sqlx::query(
                "INSERT INTO server_greetings
                (channel_id, title, body, theme, enabled, server_id, kind, revision)
                VALUES ($1, $2, $3, $4, $5, $6, $7, 1)
                ON CONFLICT (server_id, kind) DO NOTHING",
            )
        } else {
            sqlx::query(
                "UPDATE server_greetings SET channel_id = $1, title = $2, body = $3,
                theme = $4, enabled = $5, revision = revision + 1
                WHERE server_id = $6 AND kind = $7 AND revision = $8",
            )
        };
        let mut query = query
            .bind(greeting.channel.as_str())
            .bind(&greeting.title)
            .bind(&greeting.body)
            .bind(greeting.theme.key())
            .bind(i64::from(greeting.enabled))
            .bind(server.as_str())
            .bind(greeting.kind.key());
        if greeting.revision > 0 {
            query = query.bind(greeting.revision);
        }
        let outcome = query
            .execute(&self.0)
            .await
            .map_err(|_| QuesadillaError::ServerSettings)?;
        Ok(outcome.rows_affected() == 1)
    }
}
