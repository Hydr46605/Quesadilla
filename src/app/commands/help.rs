use std::sync::Arc;

use torero::components::Card;
use torero::events::InteractionKind;
use torero::{Context, Reply, Result, Router};

use super::{Announcers, about, announce, ping};
use crate::app::icon::{Icon, Icons};
use crate::app::language::{Languages, tr};
use crate::app::{greetings, ui};
use crate::config::AppConfig;

pub(crate) const OPEN: &str = "open-help";

pub(super) fn register(
    router: &mut Router,
    config: Option<&AppConfig>,
    publishers: Arc<Announcers>,
    languages: &Languages,
) -> Result<()> {
    let admins = config
        .and_then(|c| c.servers.as_ref())
        .map(|s| s.admins.clone());
    let picture = config.and_then(|c| c.help_picture.clone());
    let handler = languages.wrap(move |ctx: Context| {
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
    });
    router.chat("help", "See what you can do here", handler.clone())?;
    router.button(OPEN, handler)?;
    Ok(())
}

fn home(admin: bool, publish: bool, picture: Option<&str>, icons: &Icons) -> Result<Reply> {
    let intro = match (admin, publish) {
        (true, true) => tr(
            "Preview a greeting or write an announcement before it goes live.",
            "Prepara un saluto o un annuncio e controlla come apparirà prima di pubblicarlo.",
        ),
        (true, false) => tr(
            "Use /setup to plan both greetings. Use /config to edit just one.",
            "Con /setup prepari i saluti insieme. Con /config ne modifichi uno alla volta.",
        ),
        (false, true) => tr(
            "Write an announcement here. Only you see the draft.",
            "Scrivi un annuncio qui. La bozza la vedi solo tu.",
        ),
        (false, false) => tr(
            "Hi! Check my status or see what I do here.",
            "Ciao! Qui puoi vedere se sono online e cosa faccio nel server.",
        ),
    };
    let card = Card::new()
        .title(tr("Meet Quesadilla", "Ciao, sono Quesadilla!"))
        .text(icons.text(Icon::Happy, intro))
        .field(
            "/ping",
            icons.text(
                Icon::Ping,
                tr(
                    "See how long I've been online.",
                    "Da quanto tempo sono online.",
                ),
            ),
        )
        .field(
            "/about",
            icons.text(
                Icon::Info,
                tr("Check my version.", "Funzioni e versione del bot."),
            ),
        );
    let mut reply = ui::private(ui::illustrated(card, picture)?);
    let mut tools = Card::new().title(tr("Your server", "Il tuo server"));
    if admin {
        tools = tools.field(
            "/setup",
            icons.text(
                Icon::Home,
                tr(
                    "Preview greetings and choose channels.",
                    "Scegli i canali e prova i saluti.",
                ),
            ),
        );
        tools = tools.field(
            "/config",
            icons.text(
                Icon::Settings,
                tr(
                    "Change language, greetings or icons.",
                    "Cambia lingua, saluti o icone.",
                ),
            ),
        );
    }
    if publish {
        tools = tools.field(
            "/announce",
            icons.text(
                Icon::Notice,
                tr(
                    "Draft a notice for this channel.",
                    "Prepara un annuncio per questo canale.",
                ),
            ),
        );
    }
    if admin || publish {
        reply = reply.with_card(tools);
    }
    if admin {
        reply = reply
            .with_button(ui::primary(
                greetings::SETUP,
                tr("Start setup", "Configura saluti"),
            ))
            .with_button(ui::button(
                greetings::OPEN,
                tr("Server settings", "Impostazioni"),
            ));
    }
    if publish {
        reply = reply.with_button(ui::button(
            announce::OPEN,
            tr("Draft notice", "Nuovo annuncio"),
        ));
    }
    Ok(reply
        .with_button(ui::button(ping::OPEN, tr("Status", "Stato")))
        .with_button(ui::button(about::OPEN, tr("About", "Info"))))
}
