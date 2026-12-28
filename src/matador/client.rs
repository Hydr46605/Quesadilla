pub(super) mod request;

use std::sync::Arc;

use reqwest::header::{AUTHORIZATION, CONTENT_TYPE};
use reqwest::{Client, Method, Response, StatusCode, Url};

use crate::error::{QuesadillaError, Result};
use crate::matador::commands::{CommandDefinition, RegisteredCommand};
use crate::matador::ids::{MatadorId, ServerId};
use crate::matador::interactions::{InteractionResponse, InteractionToken};
use crate::matador::messages::MessagePayload;
use crate::matador::origin::validate_origin;
use crate::matador::rate_limit::ChannelMessageLimiter;
use crate::matador::response::read_api_response;
use crate::matador::token::BotToken;
use request::{DEFAULT_TIMEOUT, InteractionAction, RequestSpec, wait_before_retry};

const API_BASE_PATH: &str = "/api/v1";

/// Authenticated Matador REST client. Clones share the connection pool and channel limits.
#[derive(Clone)]
pub struct MatadorClient {
    http: Client,
    base_url: Url,
    token: Arc<BotToken>,
    channel_messages: Arc<ChannelMessageLimiter>,
}

#[derive(Debug, serde::Deserialize)]
pub struct BotApplication {
    pub id: MatadorId,
}

impl MatadorClient {
    pub fn new(base_url: Url, token: Arc<BotToken>) -> Result<Self> {
        validate_origin(&base_url).map_err(QuesadillaError::InvalidOrigin)?;
        let http = Client::builder()
            .timeout(DEFAULT_TIMEOUT)
            .retry(reqwest::retry::never())
            .redirect(reqwest::redirect::Policy::none())
            .user_agent(concat!("quesadilla/", env!("CARGO_PKG_VERSION")))
            .build()?;
        Ok(Self {
            http,
            base_url,
            token,
            channel_messages: Arc::new(ChannelMessageLimiter::default()),
        })
    }

    pub async fn fetch_bot_application(&self) -> Result<BotApplication> {
        let request = RequestSpec::new(Method::GET, "/bot", "/bot");
        let body = self.send(request).await?;
        Ok(serde_json::from_slice(&body)?)
    }

    /// Validate the bot identity once without retrying or returning the application ID.
    pub async fn probe_identity(&self) -> Result<()> {
        let mut request = RequestSpec::new(Method::GET, "/bot", "/bot");
        request.policy.rate_limit_retries = 0;
        let body = self.send(request).await?;
        serde_json::from_slice::<BotApplication>(&body)?;
        Ok(())
    }

    /// Replace the entire command list in one scope. `None` writes the global list.
    pub async fn replace_commands(
        &self,
        application_id: &MatadorId,
        commands: &[CommandDefinition],
        server_id: Option<&ServerId>,
    ) -> Result<()> {
        let path = format!("/apps/{application_id}/commands");
        let mut request =
            RequestSpec::new(Method::PUT, "/apps/{app}/commands", path).json(commands)?;
        if let Some(server_id) = server_id {
            request = request.query("server", server_id.as_str());
        }
        self.send(request).await?;
        Ok(())
    }

    pub async fn fetch_commands(
        &self,
        application_id: &MatadorId,
    ) -> Result<Vec<RegisteredCommand>> {
        let path = format!("/apps/{application_id}/commands");
        let request = RequestSpec::new(Method::GET, "/apps/{app}/commands", path);
        let body = self.send(request).await?;
        Ok(serde_json::from_slice(&body)?)
    }

    pub async fn delete_command(
        &self,
        application_id: &MatadorId,
        command_id: &MatadorId,
    ) -> Result<()> {
        let path = format!("/apps/{application_id}/commands/{command_id}");
        let request = RequestSpec::new(Method::DELETE, "/apps/{app}/commands/{command}", path);
        self.send(request).await?;
        Ok(())
    }

    /// Send a first answer once. The caller owns the deadline measured from event arrival.
    pub async fn answer_interaction(
        &self,
        interaction_id: &MatadorId,
        token: &InteractionToken,
        response: &InteractionResponse,
    ) -> Result<()> {
        response.validate()?;
        let request = RequestSpec::interaction(InteractionAction::Answer, interaction_id, token)
            .json(response)?;
        self.send(request).await?;
        Ok(())
    }

    /// Replace the whole answer. Repeat `update` if the initial answer updated a message.
    pub async fn edit_interaction_answer(
        &self,
        interaction_id: &MatadorId,
        token: &InteractionToken,
        response: &InteractionResponse,
    ) -> Result<()> {
        response.validate()?;
        let request = RequestSpec::interaction(InteractionAction::Edit, interaction_id, token)
            .json(response)?;
        self.send(request).await?;
        Ok(())
    }

    pub async fn withdraw_interaction_answer(
        &self,
        interaction_id: &MatadorId,
        token: &InteractionToken,
    ) -> Result<()> {
        let request = RequestSpec::interaction(InteractionAction::Withdraw, interaction_id, token);
        self.send(request).await?;
        Ok(())
    }

    pub async fn send_message(
        &self,
        channel_id: &MatadorId,
        message: &MessagePayload,
    ) -> Result<()> {
        message.validate()?;
        self.channel_messages.wait_for_slot(channel_id).await;
        let path = format!("/channels/{channel_id}/messages");
        let request =
            RequestSpec::new(Method::POST, "/channels/{channel}/messages", path).json(message)?;
        self.send(request).await?;
        Ok(())
    }

    /// Patch a channel message. Omitted fields keep their current values.
    pub async fn edit_message(
        &self,
        channel_id: &MatadorId,
        message_id: &MatadorId,
        message: &MessagePayload,
    ) -> Result<()> {
        message.validate()?;
        let path = format!("/channels/{channel_id}/messages/{message_id}");
        let request = RequestSpec::new(
            Method::PATCH,
            "/channels/{channel}/messages/{message}",
            path,
        )
        .json(message)?;
        self.send(request).await?;
        Ok(())
    }

    pub async fn delete_message(
        &self,
        channel_id: &MatadorId,
        message_id: &MatadorId,
    ) -> Result<()> {
        let path = format!("/channels/{channel_id}/messages/{message_id}");
        let request = RequestSpec::new(
            Method::DELETE,
            "/channels/{channel}/messages/{message}",
            path,
        );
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
                || spec.method == Method::POST
            {
                return read_api_response(response, &spec, &self.token).await;
            }
            wait_before_retry(&response, spec.route.pattern(), attempt).await;
            attempt += 1;
        }
    }

    async fn send_once(&self, spec: &RequestSpec, url: &Url) -> Result<Response> {
        let mut request = self
            .http
            .request(spec.method.clone(), url.clone())
            .header(AUTHORIZATION, self.token.authorization()?)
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
