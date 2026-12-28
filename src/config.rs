use reqwest::Url;

use crate::app::command_registration::CommandRegistration;
use crate::error::{QuesadillaError, Result};
use crate::matador::gateway_shard::GatewayShard;
use crate::matador::ids::ServerId;
use crate::matador::token::BotToken;

const TOKEN_VARIABLE: &str = "MATADOR_TOKEN";
const URL_VARIABLE: &str = "MATADOR_URL";
const COMMAND_SERVER_VARIABLE: &str = "MATADOR_COMMAND_SERVER_ID";
const PRUNE_COMMANDS_VARIABLE: &str = "MATADOR_DELETE_SERVER_SCOPED_COMMANDS";
const SHARD_VARIABLE: &str = "MATADOR_GATEWAY_SHARD";
const REMOVED_TEST_SERVER_VARIABLE: &str = "MATADOR_TEST_SERVER_ID";
const DEFAULT_MATADOR_URL: &str = "https://matador.chat";

#[derive(Debug)]
pub struct AppConfig {
    pub token: BotToken,
    pub base_url: Url,
    pub command_registration: CommandRegistration,
    pub gateway_shard: Option<GatewayShard>,
}

#[derive(Default)]
pub struct EnvironmentValues<'a> {
    pub token: Option<&'a str>,
    pub base_url: Option<&'a str>,
    pub command_server_id: Option<&'a str>,
    pub delete_server_scoped_commands: Option<&'a str>,
    pub gateway_shard: Option<&'a str>,
    pub test_server_id: Option<&'a str>,
}

impl AppConfig {
    pub fn load() -> Result<Self> {
        load_dotenv()?;
        let token = environment_variable(TOKEN_VARIABLE);
        let base_url = environment_variable(URL_VARIABLE);
        let command_server_id = environment_variable(COMMAND_SERVER_VARIABLE);
        let delete_server_scoped_commands = environment_variable(PRUNE_COMMANDS_VARIABLE);
        let gateway_shard = environment_variable(SHARD_VARIABLE);
        let test_server_id = environment_variable(REMOVED_TEST_SERVER_VARIABLE);
        Self::parse(EnvironmentValues {
            token: token.as_deref(),
            base_url: base_url.as_deref(),
            command_server_id: command_server_id.as_deref(),
            delete_server_scoped_commands: delete_server_scoped_commands.as_deref(),
            gateway_shard: gateway_shard.as_deref(),
            test_server_id: test_server_id.as_deref(),
        })
    }

    pub fn parse(input: EnvironmentValues<'_>) -> Result<Self> {
        reject_removed_test_server_id(input.test_server_id)?;
        let token = parse_token_input(input.token)?;
        let base_url = parse_base_url(non_empty_value(input.base_url))?;
        let command_registration = parse_command_registration(
            input.command_server_id,
            input.delete_server_scoped_commands,
        )?;
        let gateway_shard = parse_gateway_shard(input.gateway_shard)?;

        Ok(Self {
            token,
            base_url,
            command_registration,
            gateway_shard,
        })
    }
}

fn environment_variable(name: &str) -> Option<String> {
    std::env::var(name).ok()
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

fn load_dotenv() -> Result<()> {
    match dotenvy::dotenv() {
        Ok(_) => Ok(()),
        Err(error) if error.not_found() => Ok(()),
        Err(error) => Err(QuesadillaError::Dotenv {
            reason: error.to_string(),
        }),
    }
}

fn non_empty_value(value: Option<&str>) -> Option<&str> {
    value.map(str::trim).filter(|value| !value.is_empty())
}

fn parse_token_input(value: Option<&str>) -> Result<BotToken> {
    let value = non_empty_value(value).ok_or(QuesadillaError::MissingEnvironmentVariable {
        name: TOKEN_VARIABLE,
    })?;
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

fn parse_base_url(value: Option<&str>) -> Result<Url> {
    let source = value.unwrap_or(DEFAULT_MATADOR_URL);
    let url = Url::parse(source).map_err(|error| QuesadillaError::InvalidConfiguration {
        name: URL_VARIABLE,
        reason: error.to_string(),
    })?;

    validate_base_url(&url)?;
    Ok(url)
}

fn validate_base_url(url: &Url) -> Result<()> {
    if !matches!(url.scheme(), "http" | "https") {
        return Err(invalid_url_error("the scheme must be http or https"));
    }
    if url.scheme() == "http" && !is_loopback_host(url.host_str()) {
        return Err(invalid_url_error(
            "plain http is allowed only for a local mock server",
        ));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(invalid_url_error("the URL must not contain credentials"));
    }
    if url.path() != "/" || url.query().is_some() || url.fragment().is_some() {
        return Err(invalid_url_error(
            "the URL must be an origin such as https://matador.chat",
        ));
    }
    Ok(())
}

fn is_loopback_host(host: Option<&str>) -> bool {
    matches!(host, Some("localhost" | "127.0.0.1" | "::1"))
}

fn invalid_url_error(reason: &str) -> QuesadillaError {
    QuesadillaError::InvalidConfiguration {
        name: URL_VARIABLE,
        reason: reason.to_owned(),
    }
}
