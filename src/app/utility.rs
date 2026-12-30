pub(super) mod clear;
mod games;

use std::sync::Arc;

use torero::commands::{CommandOption, CommandOptionKind, PermissionMask};
use torero::components::Card;
use torero::{Client, Command, Context, Reply, Result, Router, ServerCache};

use super::commands::HELP;
use super::greetings::SETUP;
use super::language::tr;
use super::ui;
use crate::config::ServerSettings;

pub(super) const OPEN: &str = "open-utility";
const IDS: &str = "utility-ids";
const SERVER: &str = "utility-server";

pub(super) fn server_command() -> Command {
    Command::chat(
        "server",
        "Check this server's visible channels, roles and emoji",
    )
}

pub(super) fn definitions() -> [Command; 10] {
    [
        Command::chat(
            "permissions",
            "Check your current Matador permission flags privately",
        ),
        Command::chat(
            "member",
            "Show your server profile, or inspect a member as a configured admin",
        )
        .with_option(
            CommandOption::new("member", CommandOptionKind::Person).about("Server member"),
        ),
        Command::chat(
            "id",
            "Show your ID and the current channel and server IDs privately",
        ),
        Command::chat(
            "channel",
            "Show this channel's name, ID and your message permissions",
        ),
        Command::chat("roll", "Roll a die privately, with 6 sides by default").with_option(
            CommandOption::new("sides", CommandOptionKind::Number).about("2 to 1000 sides"),
        ),
        Command::chat("choose", "Pick one of your options privately").with_option(
            CommandOption::text("options")
                .about("2 to 10 choices separated by commas")
                .required(),
        ),
        Command::chat("flip", "Flip a coin privately"),
        Command::chat(
            "rps",
            "Play rock, paper, scissors against Quesadilla privately",
        ),
        Command::chat("teams", "Split names into balanced random teams privately")
            .with_option(
                CommandOption::text("names")
                    .about("2 to 24 names separated by commas, no mentions")
                    .required(),
            )
            .with_option(
                CommandOption::new("count", CommandOptionKind::Number)
                    .about("2 to 6 teams, default 2"),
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
    settings: Option<Arc<ServerSettings>>,
    directory: ServerCache,
    client: Client,
) -> Result<()> {
    let languages = settings
        .as_ref()
        .map(|s| s.languages.clone())
        .unwrap_or_default();
    let [
        permissions,
        member,
        ids,
        channel,
        roll,
        choose,
        flip,
        rps,
        teams,
        clear,
    ] = definitions();
    let cleanup = Arc::new(clear::Cleanup::new(directory.clone(), client));
    let handler = languages.wrap(move |ctx: Context| {
        let cleanup = cleanup.clone();
        async move { cleanup.handle(&ctx).await }
    });
    router.command(clear, handler.clone())?;
    router.button("cleanup", handler)?;
    let configured = settings.is_some();
    let info = languages.wrap(move |ctx: Context| {
        let settings = settings.clone();
        let directory = directory.clone();
        async move {
            let admin = settings
                .as_ref()
                .is_some_and(|s| s.admins.permits(ctx.ids()));
            let reply = match ctx.name() {
                Some(OPEN) => {
                    let mut reply = overview(
                        settings.as_ref().and_then(|s| s.tools_art.as_deref()),
                        admin,
                        admin || ctx.ids().server_id.is_some() && clear::permitted(&ctx),
                    )?;
                    if admin {
                        reply = reply.with_button(ui::button(SETUP, tr("Setup", "Configurazione")));
                    }
                    reply.with_button(ui::button(HELP, tr("← Help", "← Guida")))
                }
                Some("id" | IDS) => identifiers(&ctx),
                Some("permissions" | "utility-permissions") => {
                    let report = permission_report(
                        &ctx,
                        settings.as_ref().and_then(|s| s.channel_art.as_deref()),
                    );
                    if ctx.ids().server_id.is_some() {
                        report.with_button(ui::button(
                            "utility-bot",
                            tr("Bot permissions", "Permessi del bot"),
                        ))
                    } else {
                        report
                    }
                }
                Some("utility-bot") => {
                    super::permissions::report(&directory, &ctx, settings.as_deref())?
                }
                Some("member" | "utility-member") => profile(&directory, &ctx, admin),
                Some("channel" | "utility-channel") => channel_info(&directory, &ctx),
                Some("choose") => pick(ctx.text_option("options").unwrap_or_default()),
                Some("roll") => die(&ctx),
                Some("flip" | "coin-again") => games::coin(),
                Some("rps" | "play-rps") => games::round(None),
                Some(name) if name.starts_with("play-rps:") => {
                    games::round(ctx.component_argument())
                }
                Some("teams") => games::teams(&ctx),
                Some("server" | SERVER) if admin => details(&directory, &ctx),
                _ => ui::note(
                    tr("Admin access needed", "Accesso riservato"),
                    tr(
                        "Only a configured administrator can see server details.",
                        "Solo gli amministratori autorizzati possono consultare i dati del server.",
                    ),
                ),
            };
            Ok(
                if let Some(s) = &settings
                    && matches!(
                        ctx.name(),
                        Some(OPEN | "permissions" | "utility-permissions" | "utility-bot")
                    )
                {
                    s.navigation.show(&ctx, reply)
                } else if ctx.is_command() {
                    reply
                } else {
                    reply.update()
                },
            )
        }
    });
    for cmd in [
        permissions,
        member,
        ids,
        channel,
        roll,
        choose,
        flip,
        rps,
        teams,
    ] {
        router.command(cmd, info.clone())?;
    }
    if configured {
        router.command(server_command(), info.clone())?;
        router.button(SERVER, info.clone())?;
    }
    for action in [
        OPEN,
        IDS,
        "utility-channel",
        "utility-member",
        "utility-permissions",
        "utility-bot",
        "coin-again",
        "play-rps",
    ] {
        router.button(action, info.clone())?;
    }
    Ok(())
}

fn overview(picture: Option<&str>, admin: bool, cleanup: bool) -> Result<Reply> {
    let mut card = Card::new()
        .title(tr("Utility", "Strumenti"))
        .field(
            "/id",
            tr(
                "Show your ID and those of the channel and server.",
                "Mostra il tuo ID e quelli del canale e del server.",
            ),
        )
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
            tr(
                "Check your permissions here.",
                "Verifica i tuoi permessi qui.",
            ),
        );
    if cleanup {
        card=card.field("/clear",tr("Review recent messages before deleting them. Requires message permissions.","Controlla gli ultimi messaggi prima di eliminarli. Servono i permessi di moderazione."));
    }
    if admin {
        card = card.field(
            "/server",
            tr(
                "Check what I can see on this server.",
                "Controlla quali dati del server riesco a vedere.",
            ),
        );
    }
    let games = Card::new()
        .title(tr("Games", "Giochi"))
        .field(
            "/roll",
            tr(
                "Roll a die with 2 to 1000 sides.",
                "Lancia un dado da 2 a 1000 facce.",
            ),
        )
        .field(
            "/choose",
            tr(
                "Separate choices with commas.",
                "Separa le alternative con una virgola.",
            ),
        )
        .field(
            "/teams",
            tr(
                "Split names into balanced random teams.",
                "Dividi i nomi in squadre casuali equilibrate.",
            ),
        )
        .field(
            "/flip · /rps",
            tr(
                "Flip a coin or play rock, paper, scissors.",
                "Lancia una moneta o gioca a morra cinese.",
            ),
        )
        .footer("/teams names:Ada, Bo, Cam, Di count:2");
    let mut reply = ui::private(ui::illustrated(card, picture)?)
        .with_card(games)
        .with_button(ui::button(
            "utility-member",
            tr("My profile", "Il mio profilo"),
        ))
        .with_button(ui::button(
            "utility-permissions",
            tr("Permissions", "Permessi"),
        ))
        .with_button(ui::button("utility-channel", tr("Channel", "Canale")))
        .with_button(ui::button(IDS, tr("Show IDs", "Mostra ID")))
        .with_button(ui::button(
            "coin-again",
            tr("Flip a coin", "Lancia una moneta"),
        ))
        .with_button(ui::button(
            "play-rps",
            tr("Rock, paper, scissors", "Morra cinese"),
        ));
    if admin {
        reply = reply.with_button(ui::button(SERVER, tr("Server details", "Dati del server")));
    }
    Ok(reply)
}

fn profile(directory: &ServerCache, ctx: &Context, admin: bool) -> Reply {
    let ids = ctx.ids();
    let (Some(server), Some(actor), Some(_)) = (&ids.server_id, &ids.person_id, &ids.channel_id)
    else {
        return super::session::denied();
    };
    let member = if ctx.event().options.is_empty() {
        actor.clone()
    } else if let Ok(Some(id)) = ctx.matador_id_option("member") {
        id
    } else {
        return super::session::denied();
    };
    if !admin && member != *actor {
        return super::session::denied();
    }
    let Some(snapshot) = directory.server(server) else {
        return super::session::denied();
    };
    let name = snapshot.username(&member).map(super::session::display);
    if member != *actor && name.is_none() && snapshot.member_roles(&member).is_none() {
        return super::session::denied();
    }
    let mut card = Card::new()
        .title(name.as_deref().unwrap_or(tr("Member", "Membro")))
        .field("ID", member.as_str());
    if let Some(roles) = snapshot.member_roles(&member) {
        card = card.field(
            tr("Listed roles", "Ruoli visibili"),
            roles.len().to_string(),
        );
    }
    if let Some(server) = snapshot.name() {
        card = card.field(tr("Server", "Server"), super::session::display(server));
    }
    ui::private(card).with_button(ui::button(OPEN, tr("Utility", "Strumenti")))
}

fn permission_report(ctx: &Context, picture: Option<&str>) -> Reply {
    let Some(mask) = ctx.ids().permissions else {
        return ui::scene(
            tr("Permissions unavailable", "Permessi non disponibili"),
            tr(
                "Matador did not send permissions for this interaction.",
                "Matador non ha inviato i permessi per questa interazione.",
            ),
            picture,
        );
    };
    let mut card=Card::new().title(tr("Your permissions","I tuoi permessi")).text(tr(
        "Flags reported for this interaction. Roles and channel rules can also affect access.",
        "Permessi comunicati per questa azione. Ruoli e regole del canale possono influire sull'accesso."
    ));
    for (bit, label) in [
        (
            PermissionMask::ADMINISTRATOR,
            tr("Administrator", "Amministratore"),
        ),
        (
            PermissionMask::MANAGE_SERVER,
            tr("Manage server", "Gestione server"),
        ),
        (
            PermissionMask::MANAGE_ROLES,
            tr("Manage roles", "Gestione ruoli"),
        ),
        (
            PermissionMask::MANAGE_CHANNELS,
            tr("Manage channels", "Gestione canali"),
        ),
        (
            PermissionMask::MANAGE_MESSAGES,
            tr("Manage messages", "Gestione messaggi"),
        ),
        (
            PermissionMask::READ_HISTORY,
            tr("Read history", "Cronologia"),
        ),
        (PermissionMask::KICK_MEMBERS, tr("Kick", "Espulsioni")),
        (PermissionMask::BAN_MEMBERS, tr("Ban", "Ban")),
    ] {
        card = card.field(
            label,
            if mask.contains(bit) {
                tr("Yes", "Sì")
            } else {
                tr("Not set", "Non indicato")
            },
        );
    }
    ui::private(ui::illustrated(card, picture).expect("validated channel picture"))
        .with_button(ui::button(OPEN, tr("Utility", "Strumenti")))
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
        card = card.field(tr("Server", "Server"), server.as_str());
    }
    if ids.person_id.is_none() && ids.channel_id.is_none() && ids.server_id.is_none() {
        card = card.text(tr("No IDs available here.", "Nessun ID disponibile qui."));
    }
    ui::private(card).with_button(ui::button(OPEN, tr("← Utility", "← Strumenti")))
}

fn details(directory: &ServerCache, ctx: &Context) -> Reply {
    let server = ctx
        .ids()
        .server_id
        .as_ref()
        .and_then(|id| directory.server(id));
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

fn channel_info(directory: &ServerCache, ctx: &Context) -> Reply {
    let ids = ctx.ids();
    let (Some(server), Some(channel)) = (&ids.server_id, &ids.channel_id) else {
        return ui::note(
            tr("Channel", "Canale"),
            tr("Use /channel in a server.", "Usa /channel in un server."),
        );
    };
    let label = directory
        .server(server)
        .and_then(|s| s.text_channels().get(channel).cloned())
        .map(|s| format!("#{}", s.replace('@', "＠")))
        .unwrap_or_else(|| tr("Channel", "Canale").into());
    let grant = |bit| match ids.permissions {
        Some(p) if p.contains(PermissionMask::ADMINISTRATOR) || p.contains(bit) => tr("Yes", "Sì"),
        Some(_) => tr("No", "No"),
        None => tr("Not provided", "Non comunicato"),
    };
    ui::private(
        Card::new()
            .title(label)
            .field("ID", channel.as_str())
            .field(
                tr("Send messages", "Invio messaggi"),
                grant(PermissionMask::SEND_MESSAGES),
            )
            .field(
                tr("Read history", "Cronologia"),
                grant(PermissionMask::READ_HISTORY),
            )
            .field(
                tr("Manage messages", "Gestione messaggi"),
                grant(PermissionMask::MANAGE_MESSAGES),
            ),
    )
    .with_button(ui::button(OPEN, tr("← Utility", "← Strumenti")))
}

fn die(ctx: &Context) -> Reply {
    let sides = if ctx.event().options.is_empty() {
        Some(6.)
    } else {
        ctx.number_option("sides")
            .or_else(|| ctx.text_option("sides")?.parse::<u16>().ok().map(f64::from))
    };
    let Some(sides) = sides.filter(|s| (2.0..=1000.0).contains(s) && s.fract() == 0.0) else {
        return ui::note(
            tr("Invalid die", "Dado non valido"),
            tr(
                "Use 2 to 1000 sides.",
                "Scegli un numero intero di facce tra 2 e 1000.",
            ),
        );
    };
    ui::note(
        &format!("D{sides}"),
        &rand::random_range(1..=sides as u16).to_string(),
    )
}

fn options(raw: &str, limit: usize, length: usize) -> Option<Vec<&str>> {
    let mut values = Vec::new();
    let mut unique = std::collections::HashSet::new();
    for item in raw.split([',', '、', '，']).map(str::trim) {
        if values.len() >= limit
            || item.is_empty()
            || item.chars().count() > length
            || item.contains(['@', '<', '>'])
            || item.chars().any(|c| {
                c.is_control() || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
            })
            || !unique.insert(item.to_lowercase())
        {
            return None;
        }
        values.push(item);
    }
    (values.len() >= 2).then_some(values)
}

fn pick(raw: &str) -> Reply {
    let Some(choices) = options(raw, 10, 80) else {
        return ui::note(
            tr("Check your options", "Controlla le alternative"),
            tr(
                "Enter 2 to 10 distinct choices, separated by commas (80 characters each, no mentions).",
                "Inserisci da 2 a 10 alternative diverse, separate da virgole. Massimo 80 caratteri ciascuna, senza menzioni.",
            ),
        );
    };
    ui::note(
        tr("My pick", "La mia scelta"),
        choices[rand::random_range(0..choices.len())],
    )
}
