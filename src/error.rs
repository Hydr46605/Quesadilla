use thiserror::Error;

pub type Result<T> = std::result::Result<T, QuesadillaError>;

#[derive(Debug, Error)]
pub enum QuesadillaError {
    #[error("profile change not confirmed; check the bot profile before retrying")]
    ProfileNotConfirmed,
    #[error(
        "backup not verified; check the configured SQLite source, free space and new destination directory"
    )]
    Backup,
    #[error(
        "could not read the image or save its media key; check the file, size and working directory"
    )]
    Artwork,
    #[error(
        "could not initialize server settings; check database connectivity, file permissions and migrations"
    )]
    ServerSettings,
    #[error("missing environment variable {name}")]
    MissingEnvironmentVariable { name: &'static str },
    #[error("invalid environment variable {name}: {reason}")]
    InvalidConfiguration { name: &'static str, reason: String },
    #[error("failed to load .env: {reason}")]
    Dotenv { reason: &'static str },
    #[error("invalid Matador origin: {0}")]
    InvalidOrigin(&'static str),
    #[error("Matador API {method} {route} failed with status {status}")]
    Api {
        method: String,
        route: &'static str,
        status: u16,
    },
    #[error(transparent)]
    Matador(torero::Error),
    #[error("invalid JSON payload at line {line}, column {column}")]
    Json { line: usize, column: usize },
    #[error("connection check failed at {stage}")]
    ProbeFailed { stage: &'static str },
    #[error("registration interrupted; verify the remote catalog before restarting listeners")]
    RegistrationInterrupted,
    #[error("shutdown signal failed: {0}")]
    ShutdownSignal(#[from] std::io::Error),
}

impl From<torero::Error> for QuesadillaError {
    fn from(error: torero::Error) -> Self {
        // A GET failure can include server-provided text. Keep only the route template.
        match error {
            torero::Error::MatadorApi {
                method,
                route,
                status,
                ..
            } => Self::Api {
                method,
                route,
                status,
            },
            other => Self::Matador(other),
        }
    }
}

impl From<serde_json::Error> for QuesadillaError {
    fn from(error: serde_json::Error) -> Self {
        Self::Json {
            line: error.line(),
            column: error.column(),
        }
    }
}
