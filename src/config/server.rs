use std::collections::HashSet;
use std::fmt;
use std::sync::Arc;

use torero::ServerCache;
use torero::commands::PermissionMask;
use torero::events::InteractionContextIds;
use torero::ids::{MatadorId, ServerId};

use super::EnvironmentValues;
use crate::app::commands::Announcers;
use crate::app::language::Languages;
use crate::app::logbook::Logbook;
use crate::app::navigation::Navigation;
use crate::error::{QuesadillaError, Result};

pub(super) const ADMINS: &str = "MATADOR_CONFIG_ADMINS";
pub(super) const DATABASE: &str = "QUESADILLA_DATABASE_URL";
pub(super) const WELCOME: &str = "MATADOR_WELCOME_PICTURE";
pub(super) const GOODBYE: &str = "MATADOR_GOODBYE_PICTURE";
pub(super) const ICONS: &str = "MATADOR_ICONS_PICTURE";
pub(super) const SETUP: &str = "MATADOR_SETUP_PICTURE";
pub(super) const TEA: &str = "MATADOR_TEA_PICTURE";
pub(super) const HOME: &str = "MATADOR_HOME_PICTURE";
pub(super) const CHANNEL: &str = "MATADOR_CHANNEL_PICTURE";
pub(super) const SETTINGS: &str = "MATADOR_SETTINGS_PICTURE";
pub(super) const TOOLS: &str = "MATADOR_TOOLS_PICTURE";
pub(super) const TICKET: &str = "MATADOR_TICKET_PICTURE";
pub(super) const ROLES: &str = "MATADOR_ROLES_PICTURE";
pub(super) const MODERATION: &str = "MATADOR_MODERATION_PICTURE";
pub(super) const FAQ: &str = "MATADOR_FAQ_PICTURE";
pub(super) const BACKUP: &str = "MATADOR_BACKUP_PICTURE";
pub(super) const ARRIVAL: &str = "MATADOR_ARRIVAL_PICTURE";
pub(super) const GUARD: &str = "MATADOR_GUARD_PICTURE";
pub(super) const VERIFIED: &str = "MATADOR_VERIFIED_PICTURE";
pub(super) const TICKET_OPEN: &str = "MATADOR_TICKET_OPEN_PICTURE";
pub(super) const TICKET_DESK: &str = "MATADOR_TICKET_DESK_PICTURE";
pub(super) const TICKET_CLOSED: &str = "MATADOR_TICKET_CLOSED_PICTURE";
pub(super) const TICKET_ARCHIVE: &str = "MATADOR_TICKET_ARCHIVE_PICTURE";
pub(super) const LASTFM: &str = "LASTFM_API_KEY";

#[derive(Clone)]
pub(crate) struct Admins {
    explicit: Arc<HashSet<(ServerId, MatadorId)>>,
    pub(crate) public: bool,
    pub(crate) directory: ServerCache,
}

impl Admins {
    pub(crate) fn assignees<'a>(
        &'a self,
        server: &'a ServerId,
    ) -> impl Iterator<Item = String> + 'a {
        self.explicit
            .iter()
            .filter(move |(id, _)| id == server)
            .map(|(_, person)| person.to_string())
    }

    pub(crate) fn serves(&self, server: &ServerId) -> bool {
        self.public || self.explicit.is_empty() || self.explicit.iter().any(|(s, _)| s == server)
    }

    pub(crate) fn permits(&self, ids: &InteractionContextIds) -> bool {
        let (Some(server), Some(person), Some(channel)) =
            (&ids.server_id, &ids.person_id, &ids.channel_id)
        else {
            return false;
        };
        if self.explicit.contains(&(server.clone(), person.clone())) {
            return true;
        }
        if !self.public && !self.explicit.is_empty() {
            return false;
        }
        // Only a current administrator grant can qualify. The directory narrows
        // that grant to the owner of this server; it cannot grant access alone.
        ids.permissions
            .is_some_and(|bits| bits.contains(PermissionMask::ADMINISTRATOR))
            && self.directory.server(server).is_some_and(|s| {
                s.owner_id() == Some(person) && s.channel_ids().is_some_and(|c| c.contains(channel))
            })
    }
}

pub struct ServerSettings {
    pub(crate) languages: Languages,
    pub(crate) admins: Admins,
    pub(crate) database: String,
    pub(crate) welcome: Option<String>,
    pub(crate) goodbye: Option<String>,
    pub(crate) icons: Option<String>,
    pub(crate) setup: Option<String>,
    pub(crate) tea: Option<String>,
    pub(crate) home: Option<String>,
    pub(crate) channel_art: Option<String>,
    pub(crate) settings_art: Option<String>,
    pub(crate) tools_art: Option<String>,
    pub(crate) ticket_art: Option<String>,
    pub(crate) roles_art: Option<String>,
    pub(crate) moderation_art: Option<String>,
    pub(crate) faq_art: Option<String>,
    pub(crate) backup_art: Option<String>,
    pub(crate) arrival_art: Option<String>,
    pub(crate) guard_art: Option<String>,
    pub(crate) verified_art: Option<String>,
    pub(crate) ticket_open_art: Option<String>,
    pub(crate) ticket_desk_art: Option<String>,
    pub(crate) ticket_closed_art: Option<String>,
    pub(crate) ticket_archive_art: Option<String>,
    pub(crate) navigation: Navigation,
    pub(crate) logbook: Logbook,
    pub(crate) lastfm_key: Option<String>,
    pub(crate) publishers: Announcers,
}

impl fmt::Debug for ServerSettings {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ServerSettings")
            .field("storage", &self.storage())
            .finish_non_exhaustive()
    }
}

impl ServerSettings {
    pub(super) fn parse(
        input: &EnvironmentValues<'_>,
        cache_limit: Option<usize>,
    ) -> Result<Option<Self>> {
        let lastfm_key = lastfm(input.lastfm_key, input.config_admins.is_some())?;
        let Some(admins) = input.config_admins else {
            if input.database_url.is_some()
                || input.welcome_picture.is_some()
                || input.goodbye_picture.is_some()
                || input.icons_picture.is_some()
                || input.setup_picture.is_some()
                || input.tea_picture.is_some()
                || input.home_picture.is_some()
                || input.channel_picture.is_some()
                || input.settings_picture.is_some()
                || input.tools_picture.is_some()
                || input.ticket_picture.is_some()
                || input.roles_picture.is_some()
                || input.moderation_picture.is_some()
                || input.faq_picture.is_some()
                || input.backup_picture.is_some()
                || input.arrival_picture.is_some()
                || input.guard_picture.is_some()
                || input.verified_picture.is_some()
                || input.ticket_open_picture.is_some()
                || input.ticket_desk_picture.is_some()
                || input.ticket_closed_picture.is_some()
                || input.ticket_archive_picture.is_some()
            {
                return Err(invalid(
                    ADMINS,
                    "set administrators before configuring server features",
                ));
            }
            return Ok(None);
        };
        let public = admins.split(',').next() == Some("public");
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
            languages: Languages::default(),
            admins: Admins {
                public,
                explicit: Arc::new(admins),
                directory: ServerCache::with_limit(cache_limit.unwrap_or(100_000)),
            },
            database: database.to_owned(),
            welcome: picture(WELCOME, input.welcome_picture)?,
            goodbye: picture(GOODBYE, input.goodbye_picture)?,
            icons: picture(ICONS, input.icons_picture)?,
            setup: picture(SETUP, input.setup_picture)?,
            tea: picture(TEA, input.tea_picture)?,
            home: picture(HOME, input.home_picture)?,
            channel_art: picture(CHANNEL, input.channel_picture)?,
            settings_art: picture(SETTINGS, input.settings_picture)?,
            tools_art: picture(TOOLS, input.tools_picture)?,
            ticket_art: picture(TICKET, input.ticket_picture)?,
            roles_art: picture(ROLES, input.roles_picture)?,
            moderation_art: picture(MODERATION, input.moderation_picture)?,
            faq_art: picture(FAQ, input.faq_picture)?,
            backup_art: picture(BACKUP, input.backup_picture)?,
            arrival_art: picture(ARRIVAL, input.arrival_picture)?,
            guard_art: picture(GUARD, input.guard_picture)?,
            verified_art: picture(VERIFIED, input.verified_picture)?,
            ticket_open_art: picture(TICKET_OPEN, input.ticket_open_picture)?,
            ticket_desk_art: picture(TICKET_DESK, input.ticket_desk_picture)?,
            ticket_closed_art: picture(TICKET_CLOSED, input.ticket_closed_picture)?,
            ticket_archive_art: picture(TICKET_ARCHIVE, input.ticket_archive_picture)?,
            navigation: Navigation::default(),
            logbook: Logbook::default(),
            lastfm_key: lastfm_key.map(str::to_owned),
            publishers: Announcers::default(),
        }))
    }

    /// Installs pre-dating the scene artwork fall back to the wider feature art.
    pub(crate) fn verified_scene(&self) -> Option<&str> {
        self.verified_art.as_deref().or(self.arrival_art.as_deref())
    }

    pub(crate) fn ticket_open_scene(&self) -> Option<&str> {
        self.ticket_open_art
            .as_deref()
            .or(self.ticket_art.as_deref())
    }

    pub(crate) fn ticket_desk_scene(&self) -> Option<&str> {
        self.ticket_desk_art
            .as_deref()
            .or(self.ticket_art.as_deref())
    }

    pub(crate) fn ticket_closed_scene(&self) -> Option<&str> {
        self.ticket_closed_art
            .as_deref()
            .or(self.ticket_art.as_deref())
    }

    pub(crate) fn ticket_archive_scene(&self) -> Option<&str> {
        self.ticket_archive_art
            .as_deref()
            .or(self.ticket_art.as_deref())
    }

    pub fn storage(&self) -> &'static str {
        if self.database.starts_with("sqlite:") {
            "SQLite"
        } else {
            "PostgreSQL"
        }
    }

    pub(crate) fn servers(&self) -> Option<HashSet<ServerId>> {
        (!self.admins.public && !self.admins.explicit.is_empty()).then(|| {
            self.admins
                .explicit
                .iter()
                .map(|(s, _)| s.clone())
                .collect()
        })
    }
}

pub(super) fn administrators(value: &str) -> Result<HashSet<(ServerId, MatadorId)>> {
    if matches!(value, "owner" | "public") {
        return Ok(HashSet::new());
    }
    let error = || {
        invalid(
            ADMINS,
            "expected owner, public, or up to 256 distinct server_id:person_id pairs optionally prefixed with public,",
        )
    };
    let mut entries = HashSet::new();
    for pair in value.strip_prefix("public,").unwrap_or(value).split(',') {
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

pub(super) fn lastfm(key: Option<&str>, admins: bool) -> Result<Option<&str>> {
    let Some(key) = key else { return Ok(None) };
    if !admins {
        return Err(invalid(
            ADMINS,
            "set administrators before configuring Last.fm",
        ));
    }
    if key.len() != 32 || !key.bytes().all(|c| c.is_ascii_hexdigit()) {
        return Err(invalid(LASTFM, "expected a 32-character Last.fm API key"));
    }
    Ok(Some(key))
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::EnvironmentValues;

    fn settings(input: EnvironmentValues<'_>) -> ServerSettings {
        ServerSettings::parse(&input, Some(64))
            .expect("valid settings")
            .expect("admins configured")
    }

    #[test]
    fn scene_art_falls_back_to_the_wider_feature_art_for_older_installs() {
        let input = EnvironmentValues {
            config_admins: Some("10:20"),
            arrival_picture: Some("arrival-key"),
            ticket_picture: Some("ticket-key"),
            ..Default::default()
        };
        let parsed = settings(input);
        assert_eq!(parsed.verified_scene(), Some("arrival-key"));
        assert_eq!(parsed.ticket_open_scene(), Some("ticket-key"));
        assert_eq!(parsed.ticket_desk_scene(), Some("ticket-key"));
        assert_eq!(parsed.ticket_closed_scene(), Some("ticket-key"));
        assert_eq!(parsed.ticket_archive_scene(), Some("ticket-key"));
    }

    #[test]
    fn scene_art_prefers_the_dedicated_scene_when_installed() {
        let input = EnvironmentValues {
            config_admins: Some("10:20"),
            arrival_picture: Some("arrival-key"),
            verified_picture: Some("verified-key"),
            ticket_picture: Some("ticket-key"),
            ticket_open_picture: Some("open-key"),
            ticket_desk_picture: Some("desk-key"),
            ticket_closed_picture: Some("closed-key"),
            ticket_archive_picture: Some("archive-key"),
            ..Default::default()
        };
        let parsed = settings(input);
        assert_eq!(parsed.verified_scene(), Some("verified-key"));
        assert_eq!(parsed.ticket_open_scene(), Some("open-key"));
        assert_eq!(parsed.ticket_desk_scene(), Some("desk-key"));
        assert_eq!(parsed.ticket_closed_scene(), Some("closed-key"));
        assert_eq!(parsed.ticket_archive_scene(), Some("archive-key"));
    }
}
