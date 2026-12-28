use std::sync::Arc;

use quesadilla::app::bot::Bot;
use quesadilla::config::AppConfig;
use quesadilla::error::Result;
use quesadilla::matador::client::MatadorClient;
use quesadilla::matador::gateway::MatadorGateway;
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> Result<()> {
    initialize_tracing();
    let AppConfig {
        token,
        base_url,
        test_server_id,
    } = AppConfig::load()?;
    let token = Arc::new(token);
    let client = MatadorClient::new(base_url.clone(), Arc::clone(&token))?;
    let gateway = MatadorGateway::new(base_url, token);
    Bot::new(client, gateway, test_server_id).run().await
}

fn initialize_tracing() {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    tracing_subscriber::fmt().with_env_filter(filter).init();
}
