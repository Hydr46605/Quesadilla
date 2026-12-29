use std::sync::Arc;

use torero::components::Card;
use torero::events::InteractionKind;
use torero::{Context, Reply, Result, Router};

use super::{Announcers, about, announce, ping};
use crate::app::{greetings, ui};
use crate::config::AppConfig;

pub(super) const OPEN: &str = "open-help";

pub(super) fn register(
    router: &mut Router,
    config: Option<&AppConfig>,
    publishers: Arc<Announcers>,
) -> Result<()> {
    let admins = config
        .and_then(|c| c.servers.as_ref())
        .map(|s| s.admins.clone());
    let picture = config.and_then(|c| c.help_picture.clone());
    let handler = move |ctx: Context| {
        let ids = ctx.ids();
        let admin = matches!((&admins, &ids.server_id, &ids.person_id, &ids.channel_id),
            (Some(list), Some(server), Some(person), Some(_)) if list.permits(server, person));
        let publish = publishers.authorized_scope(&ctx).is_some();
        let reply = home(admin, publish, picture.as_deref()).map(|reply| {
            if ctx.kind() == Some(InteractionKind::Button) {
                reply.update()
            } else {
                reply
            }
        });
        std::future::ready(reply)
    };
    router.chat("help", "See what you can do here", handler.clone())?;
    router.button(OPEN, handler)?;
    Ok(())
}

fn home(admin: bool, publish: bool, picture: Option<&str>) -> Result<Reply> {
    let intro = match (admin, publish) {
        (true, true) => "Set up greetings or draft a notice. I'll show you a preview first.",
        (true, false) => {
            "Want to welcome new members? Start in the channel where they'll say hello."
        }
        (false, true) => {
            "Got news to share? Draft it here and take a private look before you post."
        }
        (false, false) => "Hi! Pick a shortcut below or type a command in chat.",
    };
    let mut card = Card::new().title("Meet Quesadilla").text(intro);
    if admin {
        card = card.field(
            "/config",
            "Choose how to greet people when they join or leave.",
        );
    }
    if publish {
        card = card.field("/announce", "Draft a notice for this channel.");
    }
    card = card
        .field("/ping", "Check how long I've been online.")
        .field("/about", "Learn about Quesadilla and check the version.");
    let mut reply = ui::private(ui::illustrated(card, picture)?);
    if admin {
        reply = reply.with_button(ui::primary(greetings::OPEN, "Server settings"));
    }
    if publish {
        reply = reply.with_button(ui::button(announce::OPEN, "Draft notice"));
    }
    Ok(reply
        .with_button(ui::button(ping::OPEN, "Status"))
        .with_button(ui::button(about::OPEN, "About")))
}
