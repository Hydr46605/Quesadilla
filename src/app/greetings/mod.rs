mod delivery;
mod icons;
mod panel;
mod store;
mod template;
#[cfg(test)]
mod tests;

use std::sync::Arc;

use torero::{Command, Router};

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
    }
    commands
}

fn setup() -> Command {
    Command::chat(
        "setup",
        "Choose greetings and optional server icons, step by step",
    )
}

pub(super) fn definition() -> Command {
    Command::chat("config", "Set welcome and goodbye messages for this server")
}

pub(super) async fn install(
    router: &mut Router,
    settings: ServerSettings,
) -> Result<(Delivery, Installer)> {
    let store = Store::open(&settings.database).await?;
    let settings = Arc::new(settings);
    let installer = Panel::register(router, store.clone(), settings.clone())?;
    Ok((Delivery::new(store, settings), installer))
}
