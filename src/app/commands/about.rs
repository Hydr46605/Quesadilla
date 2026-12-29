use torero::components::Card;
use torero::{Command, Reply, Result, Router};

use super::help;
use crate::app::ui;

pub const NAME: &str = "about";
pub(super) const OPEN: &str = "open-about";

pub fn definition() -> Command {
    Command::chat(NAME, "Learn about Quesadilla and check the version")
}

pub(super) fn register(router: &mut Router) -> Result<()> {
    router.command(definition(), |_| async { Ok(response()) })?;
    router.button(OPEN, |_| async { Ok(response().update()) })?;
    Ok(())
}

pub fn response() -> Reply {
    let card = Card::new()
        .title("Quesadilla for Matador")
        .text("I help server teams welcome new members, say goodbye and share news.")
        .field(
            "Who can see this?",
            "Just you. Help and settings are private, too.",
        )
        .footer(concat!(
            "Version ",
            env!("CARGO_PKG_VERSION"),
            "  /  Built with Torero"
        ));
    ui::private(card).with_button(ui::button(help::OPEN, "Help"))
}
