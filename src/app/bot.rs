use std::future::Future;

#[cfg(unix)]
use tokio::signal::unix::{SignalKind, signal};
use tokio::sync::mpsc;
use torero::{Bot, Client, Router};

use crate::app::command_registration::register_commands;
use crate::app::server_installations::observe;
use crate::config::AppConfig;
use crate::error::Result;

pub enum Startup {
    RegisterAndListen,
    ListenOnly,
}

pub async fn run_until(
    config: AppConfig,
    router: Router,
    startup: Startup,
    shutdown: impl Future<Output = Result<()>>,
) -> Result<()> {
    let client = Client::with_origin(config.base_url, config.token)?;
    tokio::pin!(shutdown);
    if matches!(startup, Startup::RegisterAndListen) {
        tokio::select! {
            biased;
            signal = &mut shutdown => return signal,
            result = register_commands(&client, router.commands(), &config.command_registration) => result?,
        }
    } else {
        tracing::info!("listening without changing registered commands");
    }
    let (events, receiver) = mpsc::channel(32);
    let mut bot = Bot::new(client, router).with_events(events);
    if let Some(shard) = config.gateway_shard {
        bot = bot.with_shard(shard);
    }
    // Torero drains its workers even when the signal listener itself fails.
    let mut signal = Ok(());
    let listen = bot.run_until(async { signal = shutdown.await });
    let (result, ()) = tokio::join!(listen, observe(receiver));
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
