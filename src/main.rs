#![deny(clippy::unwrap_used)]

mod cli;

use std::process::ExitCode;
use std::sync::Arc;

use cli::Action;
use quesadilla::app::bot::Bot;
use quesadilla::app::commands;
use quesadilla::config::AppConfig;
use quesadilla::error::Result;
use quesadilla::matador::client::MatadorClient;
use quesadilla::matador::gateway::MatadorGateway;
use tracing_subscriber::EnvFilter;
use tracing_subscriber::filter::filter_fn;
use tracing_subscriber::prelude::*;

#[tokio::main]
async fn main() -> ExitCode {
    let Some(action) = Action::parse(std::env::args_os().skip(1)) else {
        eprintln!("Invalid arguments. See quesadilla --help.");
        return ExitCode::from(2);
    };
    match execute(action).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("Quesadilla: {error}");
            ExitCode::FAILURE
        }
    }
}

async fn execute(action: Action) -> Result<()> {
    match action {
        Action::Help => println!("{}", cli::HELP),
        Action::Version => println!("Quesadilla {}", env!("CARGO_PKG_VERSION")),
        Action::Commands => cli::print_commands()?,
        Action::Check => {
            let (config, announcers) = AppConfig::load_with_announcers()?;
            cli::check(&config, &announcers);
        }
        Action::Probe => cli::probe(AppConfig::load()?).await?,
        Action::Run => return run().await,
    }
    Ok(())
}

async fn run() -> Result<()> {
    let (config, announcers) = AppConfig::load_with_announcers()?;
    initialize_tracing();
    let AppConfig {
        token,
        base_url,
        command_registration,
        gateway_shard,
        showcase_needs,
    } = config;
    let token = Arc::new(token);
    let client = MatadorClient::new(base_url.clone(), Arc::clone(&token))?;
    let gateway = MatadorGateway::new(base_url, token, gateway_shard);
    Bot::new(client, gateway, command_registration)
        .with_commands(commands::configured_catalog(showcase_needs, announcers))
        .run()
        .await
}

fn initialize_tracing() {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    // Transport trace events can contain headers, payloads and interaction URLs.
    tracing_subscriber::registry()
        .with(filter_fn(|metadata| {
            metadata.target().starts_with("quesadilla::")
        }))
        .with(filter)
        .with(tracing_subscriber::fmt::layer())
        .init();
}
