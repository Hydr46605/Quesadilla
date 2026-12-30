pub mod artwork;
mod backup;
mod runtime;
mod server;

use std::collections::HashMap;
use std::env::VarError;
use std::fs::File;
use std::io::{ErrorKind, Read};
use std::sync::Arc;

use torero::commands::PermissionMask;
use torero::ids::ServerId;
use torero::{BotToken, Gateway, GatewayShard, Url};

use crate::app::command_registration::CommandRegistration;
use crate::app::commands::Announcers;
use crate::error::{QuesadillaError, Result};

pub use backup::backup_sqlite;
pub use runtime::RuntimeSettings;
pub use server::ServerSettings;

const TOKEN_VARIABLE: &str = "MATADOR_TOKEN";
const URL_VARIABLE: &str = "MATADOR_URL";
const COMMAND_SERVER_VARIABLE: &str = "MATADOR_COMMAND_SERVER_ID";
const PRUNE_COMMANDS_VARIABLE: &str = "MATADOR_DELETE_SERVER_SCOPED_COMMANDS";
const SHARD_VARIABLE: &str = "MATADOR_GATEWAY_SHARD";
const SHOWCASE_NEEDS_VARIABLE: &str = "MATADOR_SHOWCASE_NEEDS";
const ANNOUNCERS_VARIABLE: &str = "MATADOR_ANNOUNCERS";
const HELP_PICTURE: &str = "MATADOR_HELP_PICTURE";
const PING_PICTURE: &str = "MATADOR_PING_PICTURE";
const REMOVED_TEST_SERVER_VARIABLE: &str = "MATADOR_TEST_SERVER_ID";
const DEFAULT_MATADOR_URL: &str = "https://matador.chat";
const MAX_DOTENV_BYTES: u64 = 64 * 1024;

#[derive(Debug)]
pub struct AppConfig {
    pub token: Arc<BotToken>,
    pub base_url: Url,
    pub command_registration: CommandRegistration,
    pub gateway_shard: Option<GatewayShard>,
    pub runtime: RuntimeSettings,
    pub servers: Option<ServerSettings>,
    pub showcase_needs: PermissionMask,
    pub(crate) help_picture: Option<String>,
    pub(crate) ping_picture: Option<String>,
}

#[derive(Default)]
pub struct EnvironmentValues<'a> {
    pub token: Option<&'a str>,
    pub base_url: Option<&'a str>,
    pub command_server_id: Option<&'a str>,
    pub delete_server_scoped_commands: Option<&'a str>,
    pub gateway_shard: Option<&'a str>,
    pub workers: Option<&'a str>,
    pub queue_capacity: Option<&'a str>,
    pub cache_entries: Option<&'a str>,
    pub config_admins: Option<&'a str>,
    pub database_url: Option<&'a str>,
    pub welcome_picture: Option<&'a str>,
    pub goodbye_picture: Option<&'a str>,
    pub icons_picture: Option<&'a str>,
    pub setup_picture: Option<&'a str>,
    pub tea_picture: Option<&'a str>,
    pub home_picture: Option<&'a str>,
    pub channel_picture: Option<&'a str>,
    pub settings_picture: Option<&'a str>,
    pub tools_picture: Option<&'a str>,
    pub ticket_picture: Option<&'a str>,
    pub roles_picture: Option<&'a str>,
    pub moderation_picture: Option<&'a str>,
    pub faq_picture: Option<&'a str>,
    pub backup_picture: Option<&'a str>,
    pub arrival_picture: Option<&'a str>,
    pub guard_picture: Option<&'a str>,
    pub verified_picture: Option<&'a str>,
    pub ticket_open_picture: Option<&'a str>,
    pub ticket_desk_picture: Option<&'a str>,
    pub ticket_closed_picture: Option<&'a str>,
    pub ticket_archive_picture: Option<&'a str>,
    pub lastfm_key: Option<&'a str>,
    pub help_picture: Option<&'a str>,
    pub ping_picture: Option<&'a str>,
    pub showcase_needs: Option<&'a str>,
    pub test_server_id: Option<&'a str>,
}

impl AppConfig {
    pub fn lastfm_enabled(&self) -> bool {
        self.servers
            .as_ref()
            .is_some_and(|s| s.lastfm_key.is_some())
    }

    pub fn load_catalog() -> Result<(PermissionMask, Announcers, bool)> {
        Self::catalog_options().map(|(mask, publishers, admins, _)| (mask, publishers, admins))
    }

    pub fn catalog_options() -> Result<(PermissionMask, Announcers, bool, bool)> {
        let file = load_dotenv()?;
        let mask = setting(SHOWCASE_NEEDS_VARIABLE, &file)?;
        let admins = setting(server::ADMINS, &file)?;
        if let Some(value) = admins.as_deref() {
            server::administrators(value)?;
        }
        Ok((
            parse_showcase_needs(mask.as_deref())?,
            load_announcers(&file)?,
            admins.is_some(),
            server::lastfm(setting(server::LASTFM, &file)?.as_deref(), admins.is_some())?.is_some(),
        ))
    }

    /// Read command settings without requiring bot credentials.
    pub fn load_command_settings() -> Result<(PermissionMask, Announcers)> {
        Self::load_catalog().map(|(mask, announcers, _)| (mask, announcers))
    }

    pub fn load_showcase_needs() -> Result<PermissionMask> {
        let value = setting(SHOWCASE_NEEDS_VARIABLE, &load_dotenv()?)?;
        parse_showcase_needs(value.as_deref())
    }

    pub fn load() -> Result<Self> {
        Self::from_settings(&load_dotenv()?)
    }

    pub fn load_with_announcers() -> Result<(Self, Announcers)> {
        let file = load_dotenv()?;
        let mut config = Self::from_settings(&file)?;
        let announcers = load_announcers(&file)?;
        if let Some(settings) = &mut config.servers {
            settings.publishers = announcers.clone();
        }
        Ok((config, announcers))
    }

    fn from_settings(file: &HashMap<String, String>) -> Result<Self> {
        let token = setting(TOKEN_VARIABLE, file)?;
        let base_url = setting(URL_VARIABLE, file)?;
        let command_server_id = setting(COMMAND_SERVER_VARIABLE, file)?;
        let delete_server_scoped_commands = setting(PRUNE_COMMANDS_VARIABLE, file)?;
        let gateway_shard = setting(SHARD_VARIABLE, file)?;
        let workers = setting(runtime::WORKERS, file)?;
        let queue_capacity = setting(runtime::QUEUE, file)?;
        let cache_entries = setting(runtime::CACHE, file)?;
        let config_admins = setting(server::ADMINS, file)?;
        let database_url = setting(server::DATABASE, file)?;
        let image = |key, enabled| -> Result<Option<String>> {
            match setting(key, file)? {
                None if enabled => artwork::installed(key),
                value => Ok(value),
            }
        };
        let welcome_picture = image(server::WELCOME, config_admins.is_some())?;
        let goodbye_picture = image(server::GOODBYE, config_admins.is_some())?;
        let icons_picture = image(server::ICONS, config_admins.is_some())?;
        let setup_picture = image(server::SETUP, config_admins.is_some())?;
        let tea_picture = image(server::TEA, config_admins.is_some())?;
        let home_picture = image(server::HOME, config_admins.is_some())?;
        let channel_picture = image(server::CHANNEL, config_admins.is_some())?;
        let settings_picture = image(server::SETTINGS, config_admins.is_some())?;
        let tools_picture = image(server::TOOLS, config_admins.is_some())?;
        let ticket_picture = image(server::TICKET, config_admins.is_some())?;
        let roles_picture = image(server::ROLES, config_admins.is_some())?;
        let moderation_picture = image(server::MODERATION, config_admins.is_some())?;
        let faq_picture = image(server::FAQ, config_admins.is_some())?;
        let backup_picture = image(server::BACKUP, config_admins.is_some())?;
        let arrival_picture = image(server::ARRIVAL, config_admins.is_some())?;
        let guard_picture = image(server::GUARD, config_admins.is_some())?;
        let verified_picture = image(server::VERIFIED, config_admins.is_some())?;
        let ticket_open_picture = image(server::TICKET_OPEN, config_admins.is_some())?;
        let ticket_desk_picture = image(server::TICKET_DESK, config_admins.is_some())?;
        let ticket_closed_picture = image(server::TICKET_CLOSED, config_admins.is_some())?;
        let ticket_archive_picture = image(server::TICKET_ARCHIVE, config_admins.is_some())?;
        let lastfm_key = setting(server::LASTFM, file)?;
        let help_picture = image(HELP_PICTURE, true)?;
        let ping_picture = image(PING_PICTURE, true)?;
        let showcase_needs = setting(SHOWCASE_NEEDS_VARIABLE, file)?;
        let test_server_id = setting(REMOVED_TEST_SERVER_VARIABLE, file)?;
        Self::parse(EnvironmentValues {
            token: token.as_deref(),
            base_url: base_url.as_deref(),
            command_server_id: command_server_id.as_deref(),
            delete_server_scoped_commands: delete_server_scoped_commands.as_deref(),
            gateway_shard: gateway_shard.as_deref(),
            workers: workers.as_deref(),
            queue_capacity: queue_capacity.as_deref(),
            cache_entries: cache_entries.as_deref(),
            config_admins: config_admins.as_deref(),
            database_url: database_url.as_deref(),
            welcome_picture: welcome_picture.as_deref(),
            goodbye_picture: goodbye_picture.as_deref(),
            icons_picture: icons_picture.as_deref(),
            setup_picture: setup_picture.as_deref(),
            tea_picture: tea_picture.as_deref(),
            home_picture: home_picture.as_deref(),
            channel_picture: channel_picture.as_deref(),
            settings_picture: settings_picture.as_deref(),
            tools_picture: tools_picture.as_deref(),
            ticket_picture: ticket_picture.as_deref(),
            roles_picture: roles_picture.as_deref(),
            moderation_picture: moderation_picture.as_deref(),
            faq_picture: faq_picture.as_deref(),
            backup_picture: backup_picture.as_deref(),
            arrival_picture: arrival_picture.as_deref(),
            guard_picture: guard_picture.as_deref(),
            verified_picture: verified_picture.as_deref(),
            ticket_open_picture: ticket_open_picture.as_deref(),
            ticket_desk_picture: ticket_desk_picture.as_deref(),
            ticket_closed_picture: ticket_closed_picture.as_deref(),
            ticket_archive_picture: ticket_archive_picture.as_deref(),
            lastfm_key: lastfm_key.as_deref(),
            help_picture: help_picture.as_deref(),
            ping_picture: ping_picture.as_deref(),
            showcase_needs: showcase_needs.as_deref(),
            test_server_id: test_server_id.as_deref(),
        })
    }

    pub fn parse(input: EnvironmentValues<'_>) -> Result<Self> {
        reject_removed_test_server_id(input.test_server_id)?;
        let token = Arc::new(parse_token_input(input.token)?);
        let base_url = parse_base_url(input.base_url, &token)?;
        let command_registration = parse_command_registration(
            input.command_server_id,
            input.delete_server_scoped_commands,
        )?;
        let gateway_shard = parse_gateway_shard(input.gateway_shard)?;
        let runtime = RuntimeSettings::parse(&input)?;

        Ok(Self {
            token,
            base_url,
            command_registration,
            gateway_shard,
            runtime,
            servers: ServerSettings::parse(&input, runtime.cache_entries())?,
            help_picture: server::picture(HELP_PICTURE, input.help_picture)?,
            ping_picture: server::picture(PING_PICTURE, input.ping_picture)?,
            showcase_needs: parse_showcase_needs(input.showcase_needs)?,
        })
    }
}

fn load_announcers(file: &HashMap<String, String>) -> Result<Announcers> {
    setting(ANNOUNCERS_VARIABLE, file)?
        .as_deref()
        .map_or_else(|| Ok(Announcers::default()), Announcers::parse)
}

fn parse_showcase_needs(value: Option<&str>) -> Result<PermissionMask> {
    value
        .map_or(Ok(PermissionMask::zero()), PermissionMask::parse)
        .map_err(|error| QuesadillaError::InvalidConfiguration {
            name: SHOWCASE_NEEDS_VARIABLE,
            reason: error.to_string(),
        })
}

fn setting(name: &'static str, file: &HashMap<String, String>) -> Result<Option<String>> {
    match std::env::var(name) {
        Ok(value) => Ok(Some(value)),
        Err(VarError::NotPresent) => Ok(file.get(name).cloned()),
        Err(VarError::NotUnicode(_)) => Err(QuesadillaError::InvalidConfiguration {
            name,
            reason: "expected valid Unicode".to_owned(),
        }),
    }
}

fn reject_removed_test_server_id(value: Option<&str>) -> Result<()> {
    if non_empty_value(value).is_some() {
        return Err(QuesadillaError::InvalidConfiguration {
            name: REMOVED_TEST_SERVER_VARIABLE,
            reason: "this variable was removed; use MATADOR_COMMAND_SERVER_ID".to_owned(),
        });
    }
    Ok(())
}

fn load_dotenv() -> Result<HashMap<String, String>> {
    match File::open(".env") {
        Ok(file) => parse_dotenv(file),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(HashMap::new()),
        Err(_) => Err(QuesadillaError::Dotenv {
            reason: "cannot open file",
        }),
    }
}

fn parse_dotenv(reader: impl Read) -> Result<HashMap<String, String>> {
    let mut contents = String::new();
    let mut limited = reader.take(MAX_DOTENV_BYTES + 1);
    limited
        .read_to_string(&mut contents)
        .map_err(|_| QuesadillaError::Dotenv {
            reason: "cannot read UTF-8 text",
        })?;
    if limited.limit() == 0 {
        return Err(QuesadillaError::Dotenv {
            reason: "file exceeds 64 KiB",
        });
    }
    dotenv_settings(&contents)
}

fn dotenv_settings(contents: &str) -> Result<HashMap<String, String>> {
    let mut settings = HashMap::new();
    let text = contents.trim_start_matches('\u{feff}');
    for entry in dotenvy::from_read_iter(text.as_bytes()) {
        let (name, value) = entry.map_err(|_| QuesadillaError::Dotenv {
            reason: "invalid assignment",
        })?;
        settings.entry(name).or_insert(value);
    }
    Ok(settings)
}

fn non_empty_value(value: Option<&str>) -> Option<&str> {
    value.map(str::trim).filter(|value| !value.is_empty())
}

fn parse_token_input(value: Option<&str>) -> Result<BotToken> {
    let value = value.filter(|text| !text.is_empty()).ok_or(
        QuesadillaError::MissingEnvironmentVariable {
            name: TOKEN_VARIABLE,
        },
    )?;
    if value == "replace-with-the-bot-token-from-the-developer-portal" {
        return Err(QuesadillaError::InvalidConfiguration {
            name: TOKEN_VARIABLE,
            reason: "replace the example value with your bot token".to_owned(),
        });
    }
    parse_token(value)
}

fn parse_token(value: &str) -> Result<BotToken> {
    BotToken::parse(value).map_err(|_| QuesadillaError::InvalidConfiguration {
        name: TOKEN_VARIABLE,
        reason: "the token must be printable ASCII without whitespace".to_owned(),
    })
}

fn parse_command_registration(
    server_id: Option<&str>,
    prune_server_scoped_commands: Option<&str>,
) -> Result<CommandRegistration> {
    let prune = parse_prune_flag(prune_server_scoped_commands)?;
    if let Some(server_id) = server_id {
        return parse_server_registration(server_id, prune);
    }
    Ok(CommandRegistration::Global {
        prune_server_scoped_commands: prune,
    })
}

fn parse_server_registration(server_id: &str, prune: bool) -> Result<CommandRegistration> {
    if prune {
        return Err(QuesadillaError::InvalidConfiguration {
            name: PRUNE_COMMANDS_VARIABLE,
            reason: "server-scoped command deletion is valid only with global registration"
                .to_owned(),
        });
    }
    let server_id =
        ServerId::parse(server_id).map_err(|_| QuesadillaError::InvalidConfiguration {
            name: COMMAND_SERVER_VARIABLE,
            reason: "the server id must be a base-10 unsigned 64-bit integer".to_owned(),
        })?;
    Ok(CommandRegistration::Server(server_id))
}

fn parse_prune_flag(value: Option<&str>) -> Result<bool> {
    match value {
        None => Ok(false),
        Some("true") => Ok(true),
        Some("false") => Ok(false),
        Some(_) => Err(QuesadillaError::InvalidConfiguration {
            name: PRUNE_COMMANDS_VARIABLE,
            reason: "the value must be exactly true or false".to_owned(),
        }),
    }
}

fn parse_gateway_shard(value: Option<&str>) -> Result<Option<GatewayShard>> {
    let Some(source) = value else {
        return Ok(None);
    };
    let (index, count) = source
        .split_once(',')
        .ok_or_else(|| invalid_shard_error("the value must use index,count"))?;
    let index = parse_shard_number(index, "index")?;
    let count = parse_shard_number(count, "count")?;
    GatewayShard::new(index, count)
        .map(Some)
        .ok_or_else(|| invalid_shard_error("count must be positive and index must be below count"))
}

fn parse_shard_number(value: &str, part: &'static str) -> Result<u32> {
    if !value.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(invalid_shard_error("use decimal digits only"));
    }
    value.parse::<u32>().map_err(|_| {
        invalid_shard_error(match part {
            "index" => "index must be a decimal unsigned integer",
            _ => "count must be a decimal unsigned integer",
        })
    })
}

fn invalid_shard_error(reason: &'static str) -> QuesadillaError {
    QuesadillaError::InvalidConfiguration {
        name: SHARD_VARIABLE,
        reason: reason.to_owned(),
    }
}

fn parse_base_url(value: Option<&str>, token: &Arc<BotToken>) -> Result<Url> {
    let source = value.unwrap_or(DEFAULT_MATADOR_URL);
    if source
        .chars()
        .any(|ch| ch.is_whitespace() || ch.is_control())
    {
        return Err(invalid_url_error(
            "unexpected whitespace or control character",
        ));
    }
    let url = Url::parse(source).map_err(|error| QuesadillaError::InvalidConfiguration {
        name: URL_VARIABLE,
        reason: error.to_string(),
    })?;

    // Use the SDK's origin policy for --check without opening a socket or HTTP pool.
    Gateway::with_origin(url.clone(), Arc::clone(token))
        .map_err(|error| invalid_url_error(&error.to_string()))?;
    Ok(url)
}

fn invalid_url_error(reason: &str) -> QuesadillaError {
    QuesadillaError::InvalidConfiguration {
        name: URL_VARIABLE,
        reason: reason.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dotenv_reads_bom_and_keeps_the_first_assignment() {
        let settings = parse_dotenv("\u{feff}KEY=first\nKEY=second\n".as_bytes()).unwrap();
        assert_eq!(settings["KEY"], "first");
    }

    #[test]
    fn dotenv_errors_never_echo_the_line() {
        let error = parse_dotenv("KEY=private-marker bad syntax".as_bytes()).unwrap_err();
        assert!(!format!("{error:?} {error}").contains("private-marker"));
    }

    #[test]
    fn dotenv_read_is_bounded() {
        assert!(parse_dotenv(std::io::repeat(b' ')).is_err());
    }
}
