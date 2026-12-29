use std::ffi::OsString;
use std::path::PathBuf;

use quesadilla::app::bot::Startup;
use quesadilla::app::command_registration::CommandRegistration;
use quesadilla::app::commands;
use quesadilla::app::greetings;
use quesadilla::config::AppConfig;
use quesadilla::error::{QuesadillaError, Result};
use torero::Client;

pub const HELP: &str = "\
Usage: quesadilla [OPTION]

With no arguments, listen without registering or deleting commands.
Set MATADOR_TOKEN in the environment or in .env in the working directory.

  --listen        Answer interactions (default; leaves registered commands unchanged)
  --register      Replace the selected catalog, apply configured cleanup and exit
  --upload-art    Upload missing bundled card images and save local media keys
  --upload-image FILE  Upload one image and print its Matador media key

Online check (official Matador only):
  --probe         Check bot identity and READY without registering or answering

Offline options (choose one):
  --check         Validate configuration and show the registration plan
  --commands      Print the command definitions as JSON without a token
  --backup-sqlite DIR  Save a verified database copy in a new private directory
  -V, --version   Print the installed version
  -h, --help      Show this help";

pub enum Action {
    Backup(PathBuf),
    Upload(Option<PathBuf>),
    Run(Startup),
    Help,
    Version,
    Commands,
    Check,
    Probe,
}

impl Action {
    pub fn parse(mut args: impl Iterator<Item = OsString>) -> Option<Self> {
        let Some(argument) = args.next() else {
            return Some(Self::Run(Startup::ListenOnly));
        };
        if argument == "--backup-sqlite" {
            let dir = args.next()?;
            return (args.next().is_none() && !dir.is_empty()).then(|| Self::Backup(dir.into()));
        }
        if argument == "--upload-image" {
            let file = args.next()?;
            return (args.next().is_none() && !file.is_empty())
                .then(|| Self::Upload(Some(file.into())));
        }
        if args.next().is_some() {
            return None;
        }
        match argument.to_str()? {
            "--upload-art" => Some(Self::Upload(None)),
            "--help" | "-h" => Some(Self::Help),
            "--version" | "-V" => Some(Self::Version),
            "--commands" => Some(Self::Commands),
            "--check" => Some(Self::Check),
            "--probe" => Some(Self::Probe),
            "--listen" => Some(Self::Run(Startup::ListenOnly)),
            "--register" => Some(Self::Run(Startup::RegisterOnly)),
            _ => None,
        }
    }
}

pub async fn probe(config: AppConfig) -> Result<()> {
    if config.base_url.as_str() != "https://matador.chat/" {
        return Err(QuesadillaError::InvalidOrigin(
            "--probe requires https://matador.chat",
        ));
    }
    let client = Client::with_origin(config.base_url, config.token)?;
    client
        .probe_identity()
        .await
        .map_err(|_| QuesadillaError::ProbeFailed {
            stage: "GET /api/v1/bot",
        })?;
    println!("Matador accepted the bot credentials.");
    let mut gateway = client.gateway();
    if let Some(shard) = config.gateway_shard {
        gateway = gateway.with_shard(shard);
    }
    gateway.probe_ready().await?;
    println!("Received READY and disconnected. No commands or messages changed.");
    Ok(())
}

pub fn print_commands() -> Result<()> {
    let (mask, announcers, admins) = AppConfig::load_catalog()?;
    let router = commands::router(mask, announcers)?;
    let catalog = greetings::catalog(&router, admins);
    println!("{}", serde_json::to_string_pretty(&catalog)?);
    Ok(())
}

pub fn check(config: &AppConfig, announcers: &commands::Announcers) {
    println!("Configuration valid locally. No network requests made.");
    println!("Default or --listen: answer interactions without changing registered commands.");
    println!("/announce enabled: {}", announcers.enabled());
    if let Some(settings) = &config.servers {
        println!(
            "/setup and /config: {} (connection not tested)",
            settings.storage()
        );
    } else {
        println!("/setup and /config disabled: no server admins configured");
    }
    println!("Only --register changes the catalog, then exits:");
    match &config.command_registration {
        CommandRegistration::Server(_) => println!("Replace commands on one configured server"),
        CommandRegistration::Global {
            prune_server_scoped_commands,
        } => {
            println!("Replace global commands");
            if *prune_server_scoped_commands {
                println!("WARNING: registration will delete all server-scoped commands.");
            }
        }
    }
    if let Some(shard) = config.gateway_shard {
        println!("Gateway shard: {shard}");
    }
    println!(
        "Per shard: {} workers, {} pending interactions",
        config.runtime.workers(),
        config.runtime.queue_capacity()
    );
    let entries = config.runtime.cache_entries().unwrap_or(100_000);
    println!("Server cache: up to {entries} entries per shard");
    match config.showcase_needs.bits() {
        0 => println!("/showcase disabled"),
        bits => println!("/showcase permission mask: {bits}"),
    }
}
