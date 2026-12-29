#![deny(clippy::unwrap_used)]

mod cli;

use std::process::ExitCode;

use cli::Action;
use quesadilla::app::bot::{self, Startup};
use quesadilla::app::commands;
use quesadilla::config::AppConfig;
use quesadilla::error::Result;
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
        Action::Run(startup) => return run(startup).await,
    }
    Ok(())
}

async fn run(startup: Startup) -> Result<()> {
    let (config, announcers) = AppConfig::load_with_announcers()?;
    initialize_tracing();
    let router = commands::for_server(config.showcase_needs, announcers, config.servers.as_ref())?;
    bot::run_until(config, router, startup, bot::shutdown_signal()).await
}

fn initialize_tracing() {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    // Transport trace events can contain headers, payloads and interaction URLs.
    tracing_subscriber::registry()
        .with(filter_fn(|metadata| {
            metadata.target().starts_with("quesadilla::")
                || metadata.target().starts_with("torero::")
        }))
        .with(filter)
        .with(tracing_subscriber::fmt::layer())
        .init();
}
