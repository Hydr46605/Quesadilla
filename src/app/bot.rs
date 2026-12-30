use std::future::Future;

#[cfg(unix)]
use tokio::signal::unix::{SignalKind, signal};
use torero::{Bot, Client, Router};

use crate::app::command_registration::register_commands;
use crate::app::diagnostics::Diagnostics;
use crate::app::{greetings, utility};
use crate::config::AppConfig;
use crate::error::{QuesadillaError, Result};

pub enum Startup {
    RegisterOnly,
    ListenOnly,
}

pub async fn run_until(
    config: AppConfig,
    mut router: Router,
    startup: Startup,
    shutdown: impl Future<Output = Result<()>>,
) -> Result<()> {
    let lastfm = config.lastfm_enabled();
    let client = Client::with_origin(config.base_url, config.token)?;
    if matches!(startup, Startup::RegisterOnly) {
        let catalog = greetings::configured_catalog(&router, config.servers.is_some(), lastfm);
        return tokio::select! {
            biased;
            signal = shutdown => signal.and(Err(QuesadillaError::RegistrationInterrupted)),
            result = register_commands(&client, &catalog, &config.command_registration) => result.map_err(Into::into),
        };
    }
    let mut diagnostics = Diagnostics::new(config.runtime, config.gateway_shard);
    let (greetings, installer) = match config.servers {
        Some(settings) => {
            diagnostics.use_directory(settings.admins.directory.clone());
            let (delivery, installer) = greetings::install(&mut router, settings, &client).await?;
            (Some(delivery), Some(installer))
        }
        None => {
            utility::register(&mut router, None, diagnostics.directory(), client.clone())?;
            (None, None)
        }
    };
    tracing::info!("listening without changing registered commands");
    let mut bot = Bot::new(client.clone(), router)
        .with_worker_limits(config.runtime.workers(), config.runtime.queue_capacity())?;
    if let Some(shard) = config.gateway_shard {
        bot = bot.with_shard(shard);
    }
    let (bot, receiver) = diagnostics.attach(bot, greetings.is_some());
    // Torero drains its workers even when the signal listener itself fails.
    let mut signal = Ok(());
    let listen = bot.run_until(async { signal = shutdown.await });
    let icons = async {
        if let Some(installer) = installer {
            installer.run(&client).await;
        }
    };
    let (result, (), ()) = tokio::join!(
        listen,
        diagnostics.observe(receiver, greetings, client.clone()),
        icons
    );
    diagnostics.report(true);
    result?;
    signal
}

#[cfg(unix)]
pub async fn shutdown_signal() -> Result<()> {
    let mut terminate = signal(SignalKind::terminate())?;
    tokio::select! {
        result = tokio::signal::ctrl_c() => result?,
        _ = terminate.recv() => {}
    }
    Ok(())
}

#[cfg(not(unix))]
pub async fn shutdown_signal() -> Result<()> {
    Ok(tokio::signal::ctrl_c().await?)
}
