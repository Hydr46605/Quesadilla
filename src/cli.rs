use std::ffi::OsString;

use quesadilla::app::command_registration::CommandRegistration;
use quesadilla::app::commands;
use quesadilla::config::AppConfig;
use quesadilla::error::Result;

pub const HELP: &str = "\
Usage: quesadilla [OPTION]

With no arguments, replace the configured Matador command list and run the bot.
Set MATADOR_TOKEN in the environment or in .env in the working directory.

Offline options (choose one):
  --check         Validate configuration and show the registration plan
  --commands      Print the command definitions as JSON without a token
  -V, --version   Print the installed version
  -h, --help      Show this help";

pub enum Action {
    Run,
    Help,
    Version,
    Commands,
    Check,
}

impl Action {
    pub fn parse(mut args: impl Iterator<Item = OsString>) -> Option<Self> {
        let Some(argument) = args.next() else {
            return Some(Self::Run);
        };
        if args.next().is_some() {
            return None;
        }
        match argument.to_str()? {
            "--help" | "-h" => Some(Self::Help),
            "--version" | "-V" => Some(Self::Version),
            "--commands" => Some(Self::Commands),
            "--check" => Some(Self::Check),
            _ => None,
        }
    }
}

pub fn print_commands() -> Result<()> {
    let catalog = commands::catalog(AppConfig::load_showcase_needs()?);
    println!("{}", serde_json::to_string_pretty(catalog.definitions())?);
    Ok(())
}

pub fn check(config: &AppConfig) {
    println!("Configuration valid locally. No network requests made.");
    match &config.command_registration {
        CommandRegistration::Server(id) => println!("Replace commands on server {id}"),
        CommandRegistration::Global {
            prune_server_scoped_commands,
        } => {
            println!("Replace global commands");
            if *prune_server_scoped_commands {
                println!("WARNING: startup will delete server-scoped commands.");
            }
        }
    }
    if let Some(shard) = config.gateway_shard {
        println!("Gateway shard: {shard}");
    }
    println!(
        "/showcase permission mask: {}",
        config.showcase_needs.bits()
    );
}
