mod delivery;
mod icons;
mod panel;
mod store;
mod template;
#[cfg(test)]
mod tests;

use std::sync::Arc;

use torero::{Client, Command, Router};

use crate::config::ServerSettings;
use crate::error::Result;

pub(super) use delivery::Delivery;
pub(super) use icons::Installer;
use panel::Panel;
use store::Store;
use template::{Greeting, Kind, Theme};

pub(super) const OPEN: &str = "open-settings";
pub(super) const SETUP: &str = "open-setup";

pub fn catalog(router: &Router, enabled: bool) -> Vec<Command> {
    let mut commands = router.commands().to_vec();
    if enabled {
        commands.push(setup());
        commands.push(definition());
        commands.push(super::utility::server_command());
        commands.extend(super::moderation::commands());
        commands.extend(super::enforcement::commands());
        commands.push(super::automod::command());
        commands.push(super::tickets::command());
        commands.push(super::tickets::faq_command());
        commands.push(super::roles::command());
        commands.extend(super::layouts::commands());
    }
    commands.extend(super::utility::definitions());
    commands
}

fn setup() -> Command {
    Command::chat(
        "setup",
        "Set up automatic messages, moderation, tickets, icons and language",
    )
}

pub(super) fn definition() -> Command {
    Command::chat(
        "config",
        "Edit server messages, moderation, tickets and language",
    )
}

pub(super) async fn install(
    router: &mut Router,
    settings: ServerSettings,
    client: &Client,
) -> Result<(Delivery, Installer)> {
    let store = Store::open(&settings.database).await?;
    let settings = Arc::new(settings);
    let installer = Panel::register(router, store.clone(), settings.clone())?;
    super::moderation::register(router, settings.clone(), store.pool())?;
    super::enforcement::register(router, settings.clone(), store.pool(), client.clone())?;
    super::automod::register(router, settings.clone(), client.clone())?;
    super::tickets::register(router, settings.clone(), store.pool(), client.clone())?;
    super::roles::register(router, settings.clone(), store.pool(), client.clone())?;
    super::layouts::register(router, settings.clone(), store.pool(), client.clone())?;
    super::utility::register(
        router,
        Some(settings.clone()),
        settings.admins.directory.clone(),
        client.clone(),
    )?;
    Ok((Delivery::new(store, settings), installer))
}
