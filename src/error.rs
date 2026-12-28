use thiserror::Error;

pub type Result<T> = std::result::Result<T, QuesadillaError>;

#[derive(Debug, Error)]
pub enum QuesadillaError {
    #[error("missing environment variable {name}")]
    MissingEnvironmentVariable { name: &'static str },
    #[error("invalid environment variable {name}: {reason}")]
    InvalidConfiguration { name: &'static str, reason: String },
    #[error("invalid Matador id `{value}`: ids must be base-10 unsigned 64-bit integers")]
    InvalidMatadorId { value: String },
    #[error("invalid bot token: tokens must be printable ASCII without whitespace")]
    InvalidBotToken,
    #[error("invalid interaction token: tokens must not be empty or contain control characters")]
    InvalidInteractionToken,
    #[error("failed to load .env: {reason}")]
    Dotenv { reason: String },
    #[error("Matador API {method} {route} failed with status {status} ({code}): {message}")]
    MatadorApi {
        method: String,
        route: &'static str,
        status: u16,
        code: String,
        message: String,
    },
    #[error("Matador response body exceeded {limit} bytes")]
    ResponseBodyTooLarge { limit: usize },
    #[error("HTTP transport failed: {0}")]
    HttpTransport(#[from] reqwest::Error),
    #[error("failed to encode or decode JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("WebSocket transport failed: {0}")]
    WebSocketTransport(#[from] tokio_tungstenite::tungstenite::Error),
    #[error("gateway configuration is invalid: {0}")]
    GatewayConfiguration(String),
    #[error("gateway {operation} timed out after {timeout_ms} ms")]
    GatewayTimeout {
        operation: &'static str,
        timeout_ms: u128,
    },
    #[error("gateway reconnection stopped after {attempts} consecutive failures")]
    GatewayReconnectsExhausted { attempts: u32 },
    #[error("shutdown signal failed: {0}")]
    ShutdownSignal(#[from] std::io::Error),
}
