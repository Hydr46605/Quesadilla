use torero::components::Card;
use torero::{Command, Context, Reply, Result, Router, ServerCache};

use super::help;
use crate::app::icon::{Icon, Icons};
use crate::app::ui;

pub const NAME: &str = "about";
pub(super) const OPEN: &str = "open-about";

pub fn definition() -> Command {
    Command::chat(NAME, "Learn about Quesadilla and check the version")
}

pub(super) fn register(router: &mut Router, directory: Option<ServerCache>) -> Result<()> {
    let handler = move |ctx: Context| {
        let icons = Icons::lookup(directory.as_ref(), ctx.ids().server_id.as_ref());
        let reply = about(&icons);
        std::future::ready(Ok(if ctx.is_command() {
            reply
        } else {
            reply.update()
        }))
    };
    router.command(definition(), handler.clone())?;
    router.button(OPEN, handler)?;
    Ok(())
}

pub fn response() -> Reply {
    about(&Icons::default())
}

fn about(icons: &Icons) -> Reply {
    let card = Card::new()
        .title("Quesadilla for Matador")
        .text(icons.text(
            Icon::Wink,
            "I help server teams welcome new members, say goodbye and share news.",
        ))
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
