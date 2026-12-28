use std::time::Duration;

use reqwest::header::RETRY_AFTER;
use reqwest::{Method, Response};
use serde::Serialize;

use crate::error::Result;
use crate::matador::ids::MatadorId;
use crate::matador::interactions::InteractionToken;

pub(crate) const DEFAULT_TIMEOUT: Duration = Duration::from_secs(10);
const INTERACTION_TIMEOUT: Duration = Duration::from_secs(4);
const MAX_RATE_LIMIT_RETRIES: usize = 3;
const MAX_RETRY_AFTER_SECONDS: f64 = 60.0;
const DEFAULT_RATE_LIMIT_DELAY_SECONDS: f64 = 1.0;

#[derive(Clone, Copy)]
pub(crate) struct RequestPolicy {
    pub(crate) timeout: Duration,
    pub(crate) rate_limit_retries: usize,
}

pub(crate) const DEFAULT_POLICY: RequestPolicy = RequestPolicy {
    timeout: DEFAULT_TIMEOUT,
    rate_limit_retries: MAX_RATE_LIMIT_RETRIES,
};
pub(crate) const INTERACTION_POLICY: RequestPolicy = RequestPolicy {
    timeout: INTERACTION_TIMEOUT,
    rate_limit_retries: 0,
};

pub(crate) struct RequestSpec {
    pub(crate) method: Method,
    pub(crate) route: &'static str,
    pub(crate) path: String,
    pub(crate) query: Vec<(&'static str, String)>,
    pub(crate) body: Option<Vec<u8>>,
    pub(crate) policy: RequestPolicy,
}

// 63 lines: constructors assemble one wire request shape; splitting them would duplicate the same policy types.
impl RequestSpec {
    // 4 parameters: method, stable route name, concrete path, and policy are independent wire-request parts.
    fn new(
        method: Method,
        route: &'static str,
        path: impl Into<String>,
        policy: RequestPolicy,
    ) -> Self {
        Self {
            method,
            route,
            path: path.into(),
            query: Vec::new(),
            body: None,
            policy,
        }
    }

    pub(crate) fn get(route: &'static str, path: impl Into<String>, policy: RequestPolicy) -> Self {
        Self::new(Method::GET, route, path, policy)
    }

    pub(crate) fn put(route: &'static str, path: impl Into<String>, policy: RequestPolicy) -> Self {
        Self::new(Method::PUT, route, path, policy)
    }

    pub(crate) fn post(
        route: &'static str,
        path: impl Into<String>,
        policy: RequestPolicy,
    ) -> Self {
        Self::new(Method::POST, route, path, policy)
    }

    pub(crate) fn patch(
        route: &'static str,
        path: impl Into<String>,
        policy: RequestPolicy,
    ) -> Self {
        Self::new(Method::PATCH, route, path, policy)
    }

    pub(crate) fn delete(
        route: &'static str,
        path: impl Into<String>,
        policy: RequestPolicy,
    ) -> Self {
        Self::new(Method::DELETE, route, path, policy)
    }

    pub(crate) fn query(mut self, key: &'static str, value: impl Into<String>) -> Self {
        self.query.push((key, value.into()));
        self
    }

    pub(crate) fn json<Body>(mut self, body: &Body) -> Result<Self>
    where
        Body: Serialize + ?Sized,
    {
        self.body = Some(serde_json::to_vec(body)?);
        Ok(self)
    }
}

pub(crate) async fn wait_before_retry(response: &Response, route: &'static str, attempt: usize) {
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
        .filter(|seconds| seconds.is_finite())
        .unwrap_or(DEFAULT_RATE_LIMIT_DELAY_SECONDS);
    Duration::from_secs_f64(seconds.clamp(0.1, MAX_RETRY_AFTER_SECONDS))
}

pub(crate) fn interaction_path(interaction_id: &MatadorId, token: &InteractionToken) -> String {
    format!(
        "/interactions/{interaction_id}/{}",
        encode_path_segment(token.as_str())
    )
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
