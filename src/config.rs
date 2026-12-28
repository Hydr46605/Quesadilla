use reqwest::Url;

use crate::error::{QuesadillaError, Result};
use crate::matador::ids::MatadorId;
use crate::matador::token::BotToken;

const TOKEN_VARIABLE: &str = "MATADOR_TOKEN";
const URL_VARIABLE: &str = "MATADOR_URL";
const TEST_SERVER_VARIABLE: &str = "MATADOR_TEST_SERVER_ID";
const DEFAULT_MATADOR_URL: &str = "https://matador.chat";

#[derive(Debug)]
pub struct AppConfig {
    pub token: BotToken,
    pub base_url: Url,
    pub test_server_id: Option<MatadorId>,
}

impl AppConfig {
    pub fn load() -> Result<Self> {
        load_dotenv()?;
        let token = std::env::var(TOKEN_VARIABLE).ok();
        let base_url = std::env::var(URL_VARIABLE).ok();
        let test_server_id = std::env::var(TEST_SERVER_VARIABLE).ok();
        Self::parse(
            token.as_deref(),
            base_url.as_deref(),
            test_server_id.as_deref(),
        )
    }

    pub fn parse(
        token: Option<&str>,
        base_url: Option<&str>,
        test_server_id: Option<&str>,
    ) -> Result<Self> {
        let token_value =
            non_empty_value(token).ok_or(QuesadillaError::MissingEnvironmentVariable {
                name: TOKEN_VARIABLE,
            })?;
        let token = parse_token(token_value)?;
        let base_url = parse_base_url(non_empty_value(base_url))?;
        let test_server_id = parse_test_server_id(non_empty_value(test_server_id))?;

        Ok(Self {
            token,
            base_url,
            test_server_id,
        })
    }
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

fn parse_token(value: &str) -> Result<BotToken> {
    BotToken::parse(value).map_err(|_| QuesadillaError::InvalidConfiguration {
        name: TOKEN_VARIABLE,
        reason: "the token must be printable ASCII without whitespace".to_owned(),
    })
}

fn parse_test_server_id(value: Option<&str>) -> Result<Option<MatadorId>> {
    value
        .map(|server_id| {
            MatadorId::parse(server_id).map_err(|_| QuesadillaError::InvalidConfiguration {
                name: TEST_SERVER_VARIABLE,
                reason: "the server id must be a base-10 unsigned 64-bit integer".to_owned(),
            })
        })
        .transpose()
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
