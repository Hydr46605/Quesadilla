use torero::components::Card;
use torero::{Command, Context, Reply, Result, Router, ServerCache};

use super::help;
use crate::app::icon::{Icon, Icons};
use crate::app::language::{Languages, tr};
use crate::app::ui;

pub const NAME: &str = "about";
pub(super) const OPEN: &str = "open-about";

pub fn definition() -> Command {
    Command::chat(NAME, "Learn about Quesadilla and check the version")
}

pub(super) fn register(
    router: &mut Router,
    directory: Option<ServerCache>,
    languages: &Languages,
) -> Result<()> {
    let handler = languages.wrap(move |ctx: Context| {
        let icons = Icons::lookup(directory.as_ref(), ctx.ids().server_id.as_ref());
        let reply = about(&icons);
        std::future::ready(Ok(if ctx.is_command() {
            reply
        } else {
            reply.update()
        }))
    });
    router.command(definition(), handler.clone())?;
    router.button(OPEN, handler)?;
    Ok(())
}

pub fn response() -> Reply {
    about(&Icons::default())
}

fn about(icons: &Icons) -> Reply {
    let card = Card::new()
        .title(tr("Quesadilla for Matador", "Quesadilla per Matador"))
        .text(icons.text(
            Icon::Wink,
            tr(
                "I help run your server with announcements, automatic messages and channel tools.",
                "Ti aiuto a gestire il server, dagli annunci ai messaggi automatici fino alla pulizia dei canali.",
            ),
        ))
        .field(
            tr("Visibility", "Visibilità"),
            tr(
                "Only you see this reply, /help and settings.",
                "Solo tu vedi questa risposta, la guida e le impostazioni.",
            ),
        )
        .footer(format!(
            "{} {}  /  Torero",
            tr("Version", "Versione"),
            env!("CARGO_PKG_VERSION")
        ));
    ui::private(card).with_button(ui::button(help::OPEN, tr("Help", "Guida")))
}
