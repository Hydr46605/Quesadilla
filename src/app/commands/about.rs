use torero::components::Card;
use torero::{Command, Context, Reply, Result, Router};

use super::help;
use crate::app::icon::{Icon, Icons};
use crate::app::language::{Languages, tr};
use crate::app::ui;
use crate::config::AppConfig;

pub const NAME: &str = "about";
pub(super) const OPEN: &str = "open-about";

pub fn definition() -> Command {
    Command::chat(NAME, "Learn about Quesadilla and check the version")
}

pub(super) fn register(
    router: &mut Router,
    config: Option<&AppConfig>,
    languages: &Languages,
) -> Result<()> {
    let server = config.and_then(|c| c.servers.as_ref());
    let directory = server.map(|s| s.admins.directory.clone());
    let picture = server
        .and_then(|s| s.home.clone())
        .or_else(|| config.and_then(|c| c.help_picture.clone()));
    let navigation = server.map(|s| s.navigation.clone()).unwrap_or_default();
    let handler = languages.wrap(move |ctx: Context| {
        let icons = Icons::lookup(directory.as_ref(), ctx.ids().server_id.as_ref());
        let reply = about(&icons, picture.as_deref());
        std::future::ready(Ok(navigation.show(&ctx, reply)))
    });
    router.command(definition(), handler.clone())?;
    router.button(OPEN, handler)?;
    Ok(())
}

pub fn response() -> Reply {
    about(&Icons::default(), None)
}

fn about(icons: &Icons, picture: Option<&str>) -> Reply {
    let card = Card::new()
        .title(tr("Quesadilla for Matador", "Quesadilla per Matador"))
        .text(icons.text(
            Icon::Wink,
            tr(
                "I help members find answers, choose roles and contact staff. Use /help to get started.",
                "Ti aiuto a trovare risposte, scegliere i ruoli e contattare lo staff. Inizia da /help.",
            ),
        ))
        .footer(format!(
            "{} {}  /  Torero",
            tr("Version", "Versione"),
            env!("CARGO_PKG_VERSION")
        ));
    ui::private(ui::illustrated(card, picture).expect("validated about picture"))
        .with_button(ui::button(help::OPEN, tr("Help", "Guida")))
}
