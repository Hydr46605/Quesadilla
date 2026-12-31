use std::sync::Arc;

use torero::components::Card;
use torero::{Context, Reply, Result, Router};

use super::{Announcers, about, announce, ping};
use crate::app::icon::{Icon, Icons};
use crate::app::language::{Languages, tr};
use crate::app::{greetings, ui, utility};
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
    let navigation = config
        .and_then(|c| c.servers.as_ref())
        .map(|s| s.navigation.clone())
        .unwrap_or_default();
    let music = config
        .and_then(|c| c.servers.as_ref())
        .is_some_and(|s| s.lastfm_key.is_some());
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
        let cleanup = ctx.ids().server_id.is_some() && utility::clear::permitted(&ctx);
        let reply = home(
            admin,
            publish,
            tools,
            support.then_some(music),
            cleanup,
            picture.as_deref(),
            &icons,
        )
        .map(|reply| navigation.show(&ctx, reply));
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
    community: Option<bool>,
    cleanup: bool,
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
            "Choose a tool below or type a command in chat.",
            "Scegli uno strumento qui sotto o scrivi un comando in chat.",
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
                tr("Check my version.", "Controlla la versione."),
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
                    "Manage roles, messages, moderation and support.",
                    "Gestisci ruoli, messaggi, moderazione e assistenza.",
                ),
            ),
        );
        tools = tools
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
                icons.text(
                    Icon::Shield,
                    tr(
                        "Warnings, member actions and AutoMod.",
                        "Avvisi, provvedimenti e filtri automatici.",
                    ),
                ),
            )
            .field(
                "/guard",
                icons.text(
                    Icon::Shield,
                    tr(
                        "Verification, log channels, anti-raid and lockdown.",
                        "Verifica, canali di log, anti-raid e lockdown.",
                    ),
                ),
            )
            .field(
                "/posts",
                icons.text(Icon::Notice, tr("Recurring posts", "Post ricorrenti")),
            )
            .field(
                "/updates",
                icons.text(Icon::Info, tr("Bot updates", "Aggiornamenti bot")),
            )
            .field(
                "/backup",
                icons.text(
                    Icon::Archive,
                    tr(
                        "Save or restore a layout.",
                        "Salva o ripristina la struttura.",
                    ),
                ),
            )
            .field("/template", tr("Discord template", "Modello Discord"));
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
    let support = community.is_some();
    if let Some(music) = community {
        let mut card = Card::new()
            .title(tr("Community", "Community"))
            .field(
                "/roles",
                icons.text(
                    Icon::Roles,
                    tr("Choose your roles.", "Scegli i tuoi ruoli."),
                ),
            )
            .field(
                "/faq",
                icons.text(
                    Icon::Book,
                    tr(
                        "Search this server's answers.",
                        "Consulta le domande frequenti.",
                    ),
                ),
            )
            .field(
                "/ticket",
                icons.text(
                    Icon::Ticket,
                    tr(
                        "Talk privately with staff.",
                        "Scrivi in privato allo staff.",
                    ),
                ),
            )
            .field(
                "/warnings",
                tr("Review your warnings.", "Consulta i tuoi avvisi."),
            );
        card = card.field("/verify", tr("Verification", "Verifica"));
        if music {
            card = card.field("/lastfm", tr("Recent tracks", "Ascolti recenti"));
        }
        reply = reply.with_card(card);
    }
    if tools_enabled {
        let mut utility = Card::new()
            .title(tr("Utility", "Strumenti"))
            .field(tr("Member", "Membro"), "/member · /id")
            .field(tr("Permissions", "Permessi"), "/channel · /permissions")
            .field(tr("Games", "Giochi"), "/rps · /flip · /roll")
            .field(tr("Random draw", "Sorteggio"), "/choose · /teams");
        if admin {
            utility = utility.field(tr("Server", "Server"), "/server");
        }
        if admin || cleanup {
            utility = utility.field(tr("Cleanup", "Pulizia"), "/clear");
        }
        reply = reply.with_card(utility);
    }
    if admin {
        reply = reply
            .with_button(ui::button("guard", tr("Security", "Sicurezza")))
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
            .with_button(ui::button("desk", tr("Ticket", "Ticket")))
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
