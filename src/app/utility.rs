mod clear;

use std::sync::Arc;

use torero::commands::{CommandOption, CommandOptionKind, PermissionMask};
use torero::components::Card;
use torero::{Client, Command, Context, Reply, Result, Router};

use super::commands::HELP;
use super::greetings::{SETUP, Store};
use super::language::tr;
use super::ui;
use crate::config::ServerSettings;

pub(super) const OPEN: &str = "open-utility";
const IDS: &str = "utility-ids";
const SERVER: &str = "utility-server";

pub(super) fn definitions() -> [Command; 3] {
    [
        Command::chat(
            "id",
            "Show your ID and the current channel and server IDs privately",
        ),
        Command::chat(
            "server",
            "Check this server's visible channels, roles and emoji",
        ),
        Command::chat(
            "clear",
            "Review up to 10 recent messages in this channel before deletion",
        )
        .needs(PermissionMask::MANAGE_MESSAGES)
        .with_option(
            CommandOption::new("count", CommandOptionKind::Number)
                .about("Number of recent messages to check (1-10). Pinned messages are skipped.")
                .required(),
        ),
    ]
}

pub(super) fn register(
    router: &mut Router,
    settings: Arc<ServerSettings>,
    store: Store,
    client: Client,
) -> Result<()> {
    let languages = settings.languages.clone();
    let [ids, server, clear] = definitions();
    let cleanup = Arc::new(clear::Cleanup::new(settings.clone(), store, client));
    let handler = languages.wrap(move |ctx: Context| {
        let cleanup = cleanup.clone();
        async move { cleanup.handle(&ctx).await }
    });
    router.command(clear, handler.clone())?;
    router.button("cleanup", handler)?;
    let info = languages.wrap(move |ctx: Context| {
        let settings = settings.clone();
        async move {
            let admin = settings.admins.permits(ctx.ids());
            let reply = match ctx.name() {
                Some(OPEN) => {
                    let mut reply = overview(&settings, admin)?;
                    if admin {
                        reply = reply.with_button(ui::button(SETUP, tr("Setup", "Configurazione")));
                    }
                    reply.with_button(ui::button(HELP, tr("← Help", "← Guida")))
                }
                Some("id" | IDS) => identifiers(&ctx),
                Some("server" | SERVER) if admin => details(&settings, &ctx),
                _ => ui::note(
                    tr("Admin access needed", "Accesso riservato"),
                    tr(
                        "Only a configured administrator can see server details.",
                        "Solo gli amministratori autorizzati possono consultare i dati del server.",
                    ),
                ),
            };
            Ok(if ctx.is_command() {
                reply
            } else {
                reply.update()
            })
        }
    });
    router.command(ids, info.clone())?;
    router.command(server, info.clone())?;
    for action in [OPEN, IDS, SERVER] {
        router.button(action, info.clone())?;
    }
    Ok(())
}

pub(super) fn overview(settings: &ServerSettings, admin: bool) -> Result<Reply> {
    let mut card = Card::new().title(tr("Utility", "Strumenti")).field(
        "/id",
        tr(
            "Show your ID and those of the channel and server.",
            "Mostra il tuo ID e quelli del canale e del server.",
        ),
    );
    if admin {
        card = card.field(
            "/server",
            tr(
                "Check what I can see on this server.",
                "Controlla quali dati del server riesco a vedere.",
            ),
        );
    }
    let mut reply = ui::private(ui::illustrated(card, settings.tools_art.as_deref())?)
        .with_button(ui::button(IDS, tr("Show IDs", "Mostra ID")));
    if admin {
        reply = reply.with_button(ui::button(SERVER, tr("Server details", "Dati del server")));
    }
    Ok(reply)
}

fn identifiers(ctx: &Context) -> Reply {
    let ids = ctx.ids();
    let mut card = Card::new().title(tr("Your IDs", "I tuoi ID"));
    if let Some(person) = &ids.person_id {
        card = card.field(tr("You", "Tu"), person.as_str());
    }
    if let Some(channel) = &ids.channel_id {
        card = card.field(tr("Channel", "Canale"), channel.as_str());
    }
    if let Some(server) = &ids.server_id {
        card = card.field("Server", server.as_str());
    }
    if ids.person_id.is_none() && ids.channel_id.is_none() && ids.server_id.is_none() {
        card = card.text(tr("No IDs available here.", "Nessun ID disponibile qui."));
    }
    ui::private(card).with_button(ui::button(OPEN, tr("← Utility", "← Strumenti")))
}

fn details(settings: &ServerSettings, ctx: &Context) -> Reply {
    let server = ctx
        .ids()
        .server_id
        .as_ref()
        .and_then(|id| settings.admins.directory.server(id));
    let count = |n: Option<usize>| {
        n.map(|n| n.to_string())
            .unwrap_or_else(|| tr("Unknown", "Non disponibile").into())
    };
    let card = Card::new()
        .title(tr("Server details", "Dati del server"))
        .text(tr(
            "Only data Matador shared with me is included.",
            "Qui trovi solo i dati che Matador mi permette di vedere.",
        ))
        .field(
            tr("Channels", "Canali"),
            count(
                server
                    .as_ref()
                    .and_then(|s| s.channel_ids())
                    .map(|c| c.len()),
            ),
        )
        .field(
            tr("Roles", "Ruoli"),
            count(server.as_ref().and_then(|s| s.roles()).map(|c| c.len())),
        )
        .field(
            "Emoji",
            count(
                server
                    .as_ref()
                    .and_then(|s| s.emoji_names())
                    .map(|c| c.len()),
            ),
        );
    ui::private(card).with_button(ui::button(OPEN, tr("← Utility", "← Strumenti")))
}
