use std::path::Path;

use sqlx::ConnectOptions;
use sqlx::sqlite::SqliteConnectOptions;

use super::{load_dotenv, server, setting};
use crate::error::{QuesadillaError, Result};

/// Take an operator-only snapshot without starting a listener or running migrations.
pub async fn backup_sqlite(dir: &Path) -> Result<()> {
    let file = load_dotenv()?;
    let admins = setting(server::ADMINS, &file)?.ok_or(QuesadillaError::Backup)?;
    server::administrators(&admins)?;
    let url =
        setting(server::DATABASE, &file)?.unwrap_or_else(|| "sqlite://quesadilla.sqlite3".into());
    if !url.starts_with("sqlite://") || url.contains(":memory:") || url.contains("mode=memory") {
        return Err(QuesadillaError::Backup);
    }
    let mut source = url
        .parse::<SqliteConnectOptions>()
        .map_err(|_| QuesadillaError::Backup)?
        .create_if_missing(false)
        .read_only(true)
        .connect()
        .await
        .map_err(|_| QuesadillaError::Backup)?;
    let version =
        sqlx::query_scalar::<_, i64>("SELECT MAX(version) FROM _sqlx_migrations WHERE success=1")
            .fetch_one(&mut source)
            .await
            .map_err(|_| QuesadillaError::Backup)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new()
            .mode(0o700)
            .create(dir)
            .map_err(|_| QuesadillaError::Backup)?;
    }
    #[cfg(not(unix))]
    std::fs::create_dir(dir).map_err(|_| QuesadillaError::Backup)?;
    let path = dir.join("quesadilla.sqlite3");
    sqlx::query("VACUUM INTO ?")
        .bind(path.to_str().ok_or(QuesadillaError::Backup)?)
        .execute(&mut source)
        .await
        .map_err(|_| QuesadillaError::Backup)?;
    let mut copy = SqliteConnectOptions::new()
        .filename(path)
        .read_only(true)
        .connect()
        .await
        .map_err(|_| QuesadillaError::Backup)?;
    let check = sqlx::query_scalar::<_, String>("PRAGMA integrity_check")
        .fetch_one(&mut copy)
        .await;
    let copied =
        sqlx::query_scalar::<_, i64>("SELECT MAX(version) FROM _sqlx_migrations WHERE success=1")
            .fetch_one(&mut copy)
            .await;
    let foreign = sqlx::query("PRAGMA foreign_key_check")
        .fetch_optional(&mut copy)
        .await;
    if check.as_deref().ok() != Some("ok")
        || copied.ok() != Some(version)
        || !matches!(foreign, Ok(None))
    {
        return Err(QuesadillaError::Backup);
    }
    Ok(())
}
