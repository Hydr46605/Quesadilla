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
    let tools = config.is_some();
    let handler = languages.wrap(move |ctx: Context| {
        let admin = admins.as_ref().is_some_and(|list| list.permits(ctx.ids()));
        let publish = publishers.authorized_scope(&ctx).is_some();
        let icons = Icons::lookup(
            admins.as_ref().map(|a| &a.directory),
            ctx.ids().server_id.as_ref(),
        );
        let support = admins
            .as_ref()
            .zip(ctx.ids().server_id.as_ref())
            .is_some_and(|(a, s)| a.serves(s));
        let reply = home(admin, publish, tools, support, picture.as_deref(), &icons).map(|reply| {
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

fn home(
    admin: bool,
    publish: bool,
    tools_enabled: bool,
    support: bool,
    picture: Option<&str>,
    icons: &Icons,
) -> Result<Reply> {
    let intro = match (admin, publish) {
        (true, true) => tr(
            "Configure your server or preview an announcement for this channel.",
            "Configura il server o prepara un annuncio per questo canale.",
        ),
        (true, false) => tr(
            "Start with /setup to choose what I do in this server.",
            "Apri /setup per scegliere come posso aiutarti a gestire il server.",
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
                tr("Check my version.", "Scopri cosa posso fare."),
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
                    "Set up messages, moderation and support.",
                    "Configura messaggi, moderazione e assistenza.",
                ),
            ),
        );
        tools = tools
            .field(
                "/template · /backup",
                tr(
                    "Import a Discord template or save this server's layout.",
                    "Importa un modello Discord o salva la struttura del server.",
                ),
            )
            .field(
                "/config",
                icons.text(
                    Icon::Settings,
                    tr(
                        "Edit existing settings.",
                        "Modifica le impostazioni del server.",
                    ),
                ),
            )
            .field(
                "/mod",
                tr(
                    "Warnings, member actions and AutoMod.",
                    "Avvisi, provvedimenti e filtri automatici.",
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
    if support {
        reply = reply.with_card(
            Card::new()
                .title(tr("Community", "Community"))
                .field("/roles", tr("Choose your roles.", "Scegli i tuoi ruoli."))
                .field(
                    "/faq",
                    tr(
                        "Search this server's answers.",
                        "Cerca nelle risposte del server.",
                    ),
                )
                .field(
                    "/ticket",
                    tr(
                        "Talk privately with staff.",
                        "Scrivi in privato allo staff.",
                    ),
                )
                .field(
                    "/warnings",
                    tr("Review your warnings.", "Consulta i tuoi avvisi."),
                ),
        );
    }
    if tools_enabled {
        let mut utility = Card::new().title(tr("Utility", "Strumenti")).field(
            "/id",
            icons.text(
                Icon::Info,
                tr(
                    "Find your ID and the channel and server IDs.",
                    "Trova il tuo ID e quelli del canale e del server.",
                ),
            ),
        );
        utility = utility
            .field(
                "/member",
                tr("Your server profile.", "Il tuo profilo nel server."),
            )
            .field(
                "/permissions",
                tr("Your current permissions.", "I tuoi permessi attuali."),
            )
            .field(
                "/channel",
                tr("Check your permissions.", "Controlla i tuoi permessi."),
            )
            .field(
                "/roll · /choose",
                tr(
                    "Roll a die or pick an option.",
                    "Lancia un dado o scegli tra alternative.",
                ),
            );
        if admin {
            utility = utility
                .field(
                    "/server",
                    tr(
                        "Count visible channels, roles and emoji.",
                        "Consulta il numero di canali, ruoli ed emoji.",
                    ),
                )
                .field(
                    "/clear",
                    tr(
                        "Preview a cleanup of this channel.",
                        "Scegli quanti messaggi eliminare da questo canale.",
                    ),
                );
        }
        reply = reply.with_card(utility);
    }
    if admin {
        reply = reply
            .with_button(ui::primary(
                greetings::SETUP,
                tr("Start setup", "Configura server"),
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
    if support {
        reply = reply
            .with_button(ui::button("desk:faq", "FAQ"))
            .with_button(ui::button("desk", "Ticket"))
            .with_button(ui::button("roles", tr("My roles", "I miei ruoli")));
    }
    if tools_enabled {
        reply = reply.with_button(ui::button(
            crate::app::utility::OPEN,
            tr("Utility", "Strumenti"),
        ));
    }
    Ok(reply
        .with_button(ui::button(ping::OPEN, tr("Status", "Stato")))
        .with_button(ui::button(about::OPEN, tr("About", "Info"))))
}
