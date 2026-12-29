use tokio::time::Instant;
use torero::components::Card;
use torero::{Command, Context, Reply, Result, Router, ServerCache};

use super::help;
use crate::app::icon::{Icon, Icons};
use crate::app::language::{Languages, tr};
use crate::app::ui;

pub const NAME: &str = "ping";
pub(super) const OPEN: &str = "open-status";
const REFRESH: &str = "ping-refresh";

pub fn definition() -> Command {
    Command::chat(NAME, "Check bot status and uptime")
}

pub(super) fn register(
    router: &mut Router,
    picture: Option<String>,
    directory: Option<ServerCache>,
    languages: &Languages,
) -> Result<()> {
    let started = Instant::now();
    let handler = languages.wrap(move |ctx: Context| {
        let icons = Icons::lookup(directory.as_ref(), ctx.ids().server_id.as_ref());
        let result = status(started, picture.as_deref(), ctx.name(), &icons);
        std::future::ready(result)
    });
    router.command(definition(), handler.clone())?;
    router.button(REFRESH, handler.clone())?;
    router.button(OPEN, handler)?;
    Ok(())
}

fn status(
    started: Instant,
    picture: Option<&str>,
    action: Option<&str>,
    icons: &Icons,
) -> Result<Reply> {
    let seconds = started.elapsed().as_secs();
    let uptime = match seconds {
        0..=59 => format!("{seconds}s"),
        60..=3599 => format!("{}m {}s", seconds / 60, seconds % 60),
        _ => format!("{}h {}m", seconds / 3600, seconds / 60 % 60),
    };
    let status = if seconds == 0 {
        tr("Just woke up.", "Mi sono appena svegliata.").to_owned()
    } else {
        format!("{} {uptime}", tr("Awake for", "Online da"))
    };
    let card = Card::new().title(tr("Pong! Right on time.", "Pong! Eccomi qui."));
    let card = if icons.available(Icon::Ping) {
        card.text(icons.text(Icon::Ping, &status))
    } else {
        card.footer(status)
    };
    let card = ui::illustrated(card, picture)?;
    if action == Some(OPEN) {
        return Ok(ui::private(card)
            .update()
            .with_button(ui::button(OPEN, tr("Refresh", "Aggiorna")))
            .with_button(ui::button(help::OPEN, tr("Back", "Indietro"))));
    }
    let reply = Reply::default()
        .with_card(card)
        .with_button(ui::button(REFRESH, tr("Refresh", "Aggiorna")));
    Ok(if action == Some(REFRESH) {
        reply.update()
    } else {
        reply
    })
}
