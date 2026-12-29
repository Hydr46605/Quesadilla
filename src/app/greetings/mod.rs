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
pub(super) use store::{ClearPolicy, Store};
use template::{Greeting, Kind, Theme};

pub(super) const OPEN: &str = "open-settings";
pub(super) const SETUP: &str = "open-setup";

pub fn catalog(router: &Router, enabled: bool) -> Vec<Command> {
    let mut commands = router.commands().to_vec();
    if enabled {
        commands.push(setup());
        commands.push(definition());
        commands.extend(super::utility::definitions());
    }
    commands
}

fn setup() -> Command {
    Command::chat(
        "setup",
        "Set up Quesadilla: messages, tools, icons and language",
    )
}

pub(super) fn definition() -> Command {
    Command::chat("config", "Manage greetings and server icons")
}

pub(super) async fn install(
    router: &mut Router,
    settings: ServerSettings,
    client: &Client,
) -> Result<(Delivery, Installer)> {
    let store = Store::open(&settings.database).await?;
    let settings = Arc::new(settings);
    let installer = Panel::register(router, store.clone(), settings.clone())?;
    super::utility::register(router, settings.clone(), store.clone(), client.clone())?;
    Ok((Delivery::new(store, settings), installer))
}
