use std::sync::Arc;
use std::time::Duration;

use reqwest::header::{AUTHORIZATION, CONTENT_TYPE, RETRY_AFTER};
use reqwest::{Client, Method, Response, StatusCode, Url};
use serde::Serialize;

use crate::error::Result;
use crate::matador::commands::CommandDefinition;
use crate::matador::ids::MatadorId;
use crate::matador::interactions::{InteractionResponse, InteractionToken};
use crate::matador::response::read_api_response;
use crate::matador::token::BotToken;

const API_BASE_PATH: &str = "/api/v1";
const DEFAULT_TIMEOUT: Duration = Duration::from_secs(10);
const INTERACTION_TIMEOUT: Duration = Duration::from_secs(4);
const MAX_RATE_LIMIT_RETRIES: usize = 3;
const MAX_RETRY_AFTER_SECONDS: f64 = 60.0;
const DEFAULT_RATE_LIMIT_DELAY_SECONDS: f64 = 1.0;

#[derive(Clone, Copy)]
struct RequestPolicy {
    timeout: Duration,
    rate_limit_retries: usize,
}

const DEFAULT_POLICY: RequestPolicy = RequestPolicy {
    timeout: DEFAULT_TIMEOUT,
    rate_limit_retries: MAX_RATE_LIMIT_RETRIES,
};
const INTERACTION_POLICY: RequestPolicy = RequestPolicy {
    timeout: INTERACTION_TIMEOUT,
    rate_limit_retries: 0,
};

struct RequestSpec {
    method: Method,
    route: &'static str,
    path: String,
    query: Vec<(&'static str, String)>,
    body: Option<Vec<u8>>,
    policy: RequestPolicy,
}

impl RequestSpec {
    fn get(route: &'static str, path: impl Into<String>, policy: RequestPolicy) -> Self {
        Self {
            method: Method::GET,
            route,
            path: path.into(),
            query: Vec::new(),
            body: None,
            policy,
        }
    }

    fn put(route: &'static str, path: impl Into<String>, policy: RequestPolicy) -> Self {
        Self {
            method: Method::PUT,
            route,
            path: path.into(),
            query: Vec::new(),
            body: None,
            policy,
        }
    }

    fn post(route: &'static str, path: impl Into<String>, policy: RequestPolicy) -> Self {
        Self {
            method: Method::POST,
            route,
            path: path.into(),
            query: Vec::new(),
            body: None,
            policy,
        }
    }

    fn query(mut self, key: &'static str, value: impl Into<String>) -> Self {
        self.query.push((key, value.into()));
        self
    }

    fn json<Body>(mut self, body: &Body) -> Result<Self>
    where
        Body: Serialize + ?Sized,
    {
        self.body = Some(serde_json::to_vec(body)?);
        Ok(self)
    }
}

pub struct MatadorClient {
    http: Client,
    base_url: Url,
    token: Arc<BotToken>,
}

#[derive(Debug, serde::Deserialize)]
pub struct BotApplication {
    pub id: MatadorId,
}

impl MatadorClient {
    pub fn new(base_url: Url, token: Arc<BotToken>) -> Result<Self> {
        let http = Client::builder()
            .timeout(DEFAULT_TIMEOUT)
            .redirect(reqwest::redirect::Policy::none())
            .user_agent(concat!("quesadilla/", env!("CARGO_PKG_VERSION")))
            .build()?;
        Ok(Self {
            http,
            base_url,
            token,
        })
    }

    pub async fn fetch_bot_application(&self) -> Result<BotApplication> {
        let request = RequestSpec::get("/bot", "/bot", DEFAULT_POLICY);
        let body = self.send(request).await?;
        Ok(serde_json::from_slice(&body)?)
    }

    pub async fn replace_commands(
        &self,
        application_id: &MatadorId,
        commands: &[CommandDefinition],
        test_server_id: Option<&MatadorId>,
    ) -> Result<()> {
        let path = format!("/apps/{application_id}/commands");
        let mut request =
            RequestSpec::put("/apps/{app}/commands", path, DEFAULT_POLICY).json(commands)?;
        if let Some(server_id) = test_server_id {
            request = request.query("server", server_id.as_str());
        }
        self.send(request).await?;
        Ok(())
    }

    pub async fn answer_interaction(
        &self,
        interaction_id: &MatadorId,
        token: &InteractionToken,
        response: &InteractionResponse,
    ) -> Result<()> {
        let path = format!(
            "/interactions/{interaction_id}/{}",
            encode_path_segment(token.as_str())
        );
        response.validate()?;
        let request = RequestSpec::post("/interactions/{id}/{token}", path, INTERACTION_POLICY)
            .json(response)?;
        self.send(request).await?;
        Ok(())
    }

    async fn send(&self, spec: RequestSpec) -> Result<Vec<u8>> {
        let url = self.build_api_url(&spec);
        let mut attempt = 0;
        loop {
            let response = self.send_once(&spec, &url).await?;
            if response.status() != StatusCode::TOO_MANY_REQUESTS
                || attempt == spec.policy.rate_limit_retries
            {
                return read_api_response(response, spec.method.as_str(), spec.route).await;
            }
            wait_before_retry(&response, spec.route, attempt).await;
            attempt += 1;
        }
    }

    async fn send_once(&self, spec: &RequestSpec, url: &Url) -> Result<Response> {
        let mut request = self
            .http
            .request(spec.method.clone(), url.clone())
            .header(AUTHORIZATION, format!("Bot {}", self.token.as_str()))
            .timeout(spec.policy.timeout);
        if let Some(bytes) = &spec.body {
            request = request
                .header(CONTENT_TYPE, "application/json")
                .body(bytes.clone());
        }
        Ok(request.send().await.map_err(|error| error.without_url())?)
    }

    fn build_api_url(&self, spec: &RequestSpec) -> Url {
        let mut url = self.base_url.clone();
        url.set_path(&format!("{API_BASE_PATH}{}", spec.path));
        if !spec.query.is_empty() {
            let mut pairs = url.query_pairs_mut();
            for (key, value) in &spec.query {
                pairs.append_pair(key, value);
            }
        }
        url
    }
}

async fn wait_before_retry(response: &Response, route: &'static str, attempt: usize) {
    let delay = calculate_rate_limit_delay(response);
    tracing::warn!(
        route,
        attempt = attempt + 1,
        delay_ms = delay.as_millis(),
        "Matador rate limited the request; retrying"
    );
    tokio::time::sleep(delay).await;
}

fn calculate_rate_limit_delay(response: &Response) -> Duration {
    let seconds = response
        .headers()
        .get(RETRY_AFTER)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<f64>().ok())
        .unwrap_or(DEFAULT_RATE_LIMIT_DELAY_SECONDS);
    Duration::from_secs_f64(seconds.clamp(0.1, MAX_RETRY_AFTER_SECONDS))
}

fn encode_path_segment(value: &str) -> String {
    let mut encoded = String::with_capacity(value.len());
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            encoded.push(char::from(byte));
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    encoded
}
