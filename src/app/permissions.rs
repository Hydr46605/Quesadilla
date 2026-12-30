use torero::commands::PermissionMask as Mask;
use torero::components::Card;
use torero::events::RoleEvidence;
use torero::{Context, Reply, Result, ServerCache};

use super::icon::{Icon, Icons};
use super::language::tr;
use super::ui;
use crate::config::ServerSettings;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Feature {
    Messages,
    Roles,
    Tickets,
    Moderation,
    Filters,
    Icons,
}

impl Feature {
    pub const ALL: [Self; 6] = [
        Self::Messages,
        Self::Roles,
        Self::Tickets,
        Self::Moderation,
        Self::Filters,
        Self::Icons,
    ];

    pub fn flag(self) -> i64 {
        1 << self as u8
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Messages => "messages",
            Self::Roles => "roles",
            Self::Tickets => "tickets",
            Self::Moderation => "moderation",
            Self::Filters => "filters",
            Self::Icons => "emoji",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::Messages => tr("Auto messages", "Messaggi automatici"),
            Self::Roles => tr("Roles", "Ruoli"),
            Self::Tickets => tr("Ticket", "Ticket"),
            Self::Moderation => tr("Moderation", "Moderazione"),
            Self::Filters => "AutoMod",
            Self::Icons => tr("Icons", "Icone"),
        }
    }

    fn requirement(self) -> Option<(Mask, &'static str)> {
        match self {
            Self::Messages | Self::Tickets => Some((
                Mask::VIEW_CHANNELS | Mask::SEND_MESSAGES,
                tr("Post in channel", "Pubblicare nel canale"),
            )),
            Self::Roles => Some((Mask::MANAGE_ROLES, tr("Manage roles", "Gestione ruoli"))),
            Self::Moderation => Some((
                Mask::KICK_MEMBERS | Mask::BAN_MEMBERS,
                tr("Kick and ban", "Espulsioni e ban"),
            )),
            Self::Filters => Some((Mask::MANAGE_SERVER, tr("Manage server", "Gestione server"))),
            Self::Icons => None,
        }
    }
}

pub(super) fn emoji_help() -> &'static str {
    tr(
        "Check my role in Server settings → Roles. Allow emoji creation if available, then retry. Avoid granting full access.",
        "Controlla il mio ruolo in Impostazioni server → Ruoli. Se disponibile, autorizza la creazione di emoji e riprova. Evita l'accesso completo.",
    )
}

fn evidence_label(evidence: Option<&RoleEvidence>, required: Mask) -> &'static str {
    let unknown = tr("Check in Matador", "Verifica su Matador");
    let Some(evidence) = evidence else {
        return unknown;
    };
    if required.contains(Mask::SEND_MESSAGES)
        && evidence
            .overwrites
            .is_none_or(|rules| (rules.deny.bits() | rules.allow.bits()) & required.bits() != 0)
    {
        return unknown;
    }
    if evidence.listed.contains(required) {
        tr("On my roles", "Nei miei ruoli")
    } else {
        tr("Not on my roles", "Assente dai miei ruoli")
    }
}

pub(super) fn checks(directory: &ServerCache, ctx: &Context, selection: i64) -> Card {
    let bot = directory
        .interaction_roles(ctx.ids())
        .ok()
        .and_then(|r| r.bot.ok());
    let mut card = Card::new().title(tr("Bot permissions", "Permessi del bot"));
    let installed = Icons::lookup(Some(directory), ctx.ids().server_id.as_ref()).count()
        == Some(Icon::ALL.len());
    let ready = || format!("{0}/{0}", Icon::ALL.len());
    if bot
        .as_ref()
        .is_some_and(|b| b.listed.contains(Mask::ADMINISTRATOR))
    {
        card=card.text(tr(
            "I have Administrator. Check role order and channel rules in Matador if something fails.",
            "Ho il permesso Amministratore. Se qualcosa non funziona, controlla la gerarchia e le regole del canale su Matador.",
        ));
        if selection & Feature::Icons.flag() != 0 {
            card = card.field(
                Feature::Icons.title(),
                if installed {
                    ready()
                } else {
                    tr(
                        "Try installing the icons from /setup.",
                        "Prova a installare le icone da /setup.",
                    )
                    .to_owned()
                },
            );
        }
        return card;
    }
    card=card.text(tr("These are the permissions on my roles. Channel rules and role order can affect access.",
                 "Questi sono i permessi dei miei ruoli. Le regole del canale e la gerarchia possono limitare l'accesso."));
    for feature in Feature::ALL {
        if selection & feature.flag() == 0 {
            continue;
        }
        let label = match feature.requirement() {
            Some((mask, name)) => format!("{name} · {}", evidence_label(bot.as_ref(), mask)),
            None if installed => ready(),
            None => tr("Check in Matador", "Verifica su Matador").into(),
        };
        card = card.field(feature.title(), label);
    }
    card
}

pub(super) fn report(
    directory: &ServerCache,
    ctx: &Context,
    settings: Option<&ServerSettings>,
) -> Result<Reply> {
    if ctx.ids().server_id.is_none() {
        return Ok(super::session::denied());
    }
    let picture = settings.and_then(|s| s.tools_art.as_deref());
    let reply = ui::private(ui::illustrated(checks(directory, ctx, 63), picture)?)
        .with_button(ui::button("utility-bot", tr("Refresh", "Aggiorna")))
        .with_button(ui::button(
            "utility-permissions",
            tr("Your permissions", "I tuoi permessi"),
        ));
    Ok(reply)
}
