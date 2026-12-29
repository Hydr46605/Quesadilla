use std::sync::Arc;

use torero::components::Card;
use torero::events::InteractionKind;
use torero::{Context, Reply, Result, Router};

use super::{Announcers, about, announce, ping};
use crate::app::icon::{Icon, Icons};
use crate::app::{greetings, ui};
use crate::config::AppConfig;

pub(crate) const OPEN: &str = "open-help";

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
        let admin = admins.as_ref().is_some_and(|list| list.permits(ctx.ids()));
        let publish = publishers.authorized_scope(&ctx).is_some();
        let icons = Icons::lookup(
            admins.as_ref().map(|a| &a.directory),
            ctx.ids().server_id.as_ref(),
        );
        let reply = home(admin, publish, picture.as_deref(), &icons).map(|reply| {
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

fn home(admin: bool, publish: bool, picture: Option<&str>, icons: &Icons) -> Result<Reply> {
    let intro = match (admin, publish) {
        (true, true) => "Set up greetings or draft a notice. I'll show you a preview first.",
        (true, false) => "Start with setup, or go straight to your saved settings.",
        (false, true) => {
            "Got news to share? Draft it here and take a private look before you post."
        }
        (false, false) => "Hi! Pick a shortcut below or type a command in chat.",
    };
    let card = Card::new()
        .title("Meet Quesadilla")
        .text(icons.text(Icon::Happy, intro))
        .field(
            "/ping",
            icons.text(Icon::Ping, "Check how long I've been online."),
        )
        .field("/about", icons.text(Icon::Info, "Learn about Quesadilla."));
    let mut reply = ui::private(ui::illustrated(card, picture)?);
    let mut tools = Card::new().title("Your server");
    if admin {
        tools = tools.field(
            "/setup",
            icons.text(Icon::Home, "Set up greetings and server icons."),
        );
        tools = tools.field(
            "/config",
            icons.text(Icon::Settings, "Edit greetings or manage icons."),
        );
    }
    if publish {
        tools = tools.field(
            "/announce",
            icons.text(Icon::Notice, "Draft a notice for this channel."),
        );
    }
    if admin || publish {
        reply = reply.with_card(tools);
    }
    if admin {
        reply = reply
            .with_button(ui::primary(greetings::SETUP, "Start setup"))
            .with_button(ui::button(greetings::OPEN, "Server settings"));
    }
    if publish {
        reply = reply.with_button(ui::button(announce::OPEN, "Draft notice"));
    }
    Ok(reply
        .with_button(ui::button(ping::OPEN, "Status"))
        .with_button(ui::button(about::OPEN, "About")))
}
