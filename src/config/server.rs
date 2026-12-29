use std::collections::HashSet;
use std::fmt;
use std::sync::Arc;

use torero::ids::{MatadorId, ServerId};

use super::EnvironmentValues;
use crate::error::{QuesadillaError, Result};

pub(super) const ADMINS: &str = "MATADOR_CONFIG_ADMINS";
pub(super) const DATABASE: &str = "QUESADILLA_DATABASE_URL";
pub(super) const WELCOME: &str = "MATADOR_WELCOME_PICTURE";
pub(super) const GOODBYE: &str = "MATADOR_GOODBYE_PICTURE";

#[derive(Clone)]
pub(crate) struct Admins(Arc<HashSet<(ServerId, MatadorId)>>);

impl Admins {
    pub(crate) fn permits(&self, server: &ServerId, person: &MatadorId) -> bool {
        self.0.contains(&(server.clone(), person.clone()))
    }
}

pub struct ServerSettings {
    pub(crate) admins: Admins,
    pub(crate) database: String,
    pub(crate) welcome: Option<String>,
    pub(crate) goodbye: Option<String>,
}

impl fmt::Debug for ServerSettings {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ServerSettings")
            .field("storage", &self.storage())
            .finish_non_exhaustive()
    }
}

impl ServerSettings {
    pub(super) fn parse(input: &EnvironmentValues<'_>) -> Result<Option<Self>> {
        let Some(admins) = input.config_admins else {
            if input.database_url.is_some()
                || input.welcome_picture.is_some()
                || input.goodbye_picture.is_some()
            {
                return Err(invalid(
                    ADMINS,
                    "set administrators before configuring greetings",
                ));
            }
            return Ok(None);
        };
        let admins = administrators(admins)?;
        let database = input
            .database_url
            .unwrap_or("sqlite://quesadilla.sqlite3?mode=rwc");
        let valid = if database.starts_with("sqlite://") {
            !database.contains(":memory:")
                && !database.contains("mode=memory")
                && database.len() > "sqlite://".len()
                && database
                    .parse::<sqlx::sqlite::SqliteConnectOptions>()
                    .is_ok()
        } else {
            (database.starts_with("postgres://") || database.starts_with("postgresql://"))
                && database.parse::<sqlx::postgres::PgConnectOptions>().is_ok()
        };
        if !valid || database.chars().any(char::is_whitespace) {
            return Err(invalid(
                DATABASE,
                "expected a persistent sqlite:// or PostgreSQL URL",
            ));
        }
        Ok(Some(Self {
            admins: Admins(Arc::new(admins)),
            database: database.to_owned(),
            welcome: picture(WELCOME, input.welcome_picture)?,
            goodbye: picture(GOODBYE, input.goodbye_picture)?,
        }))
    }

    pub fn storage(&self) -> &'static str {
        if self.database.starts_with("sqlite:") {
            "SQLite"
        } else {
            "PostgreSQL"
        }
    }

    pub(crate) fn servers(&self) -> HashSet<ServerId> {
        self.admins.0.iter().map(|(s, _)| s.clone()).collect()
    }
}

pub(super) fn administrators(value: &str) -> Result<HashSet<(ServerId, MatadorId)>> {
    let error = || {
        invalid(
            ADMINS,
            "expected up to 256 distinct server_id:person_id pairs",
        )
    };
    let mut entries = HashSet::new();
    for pair in value.split(',') {
        let (server, person) = pair.split_once(':').ok_or_else(error)?;
        let key = (
            ServerId::parse(server).map_err(|_| error())?,
            MatadorId::parse(person).map_err(|_| error())?,
        );
        if entries.len() >= 256 || !entries.insert(key) {
            return Err(error());
        }
    }
    Ok(entries)
}

pub(super) fn picture(name: &'static str, input: Option<&str>) -> Result<Option<String>> {
    let Some(value) = input else { return Ok(None) };
    if !(1..=256).contains(&value.len())
        || !value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
        || value.starts_with('.')
    {
        return Err(invalid(
            name,
            "expected a Matador picture key, not a URL or file path",
        ));
    }
    Ok(Some(value.to_owned()))
}

fn invalid(name: &'static str, reason: &str) -> QuesadillaError {
    QuesadillaError::InvalidConfiguration {
        name,
        reason: reason.to_owned(),
    }
}
