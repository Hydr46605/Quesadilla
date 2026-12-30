use serde::{Deserialize, Serialize};

use super::*;

#[derive(Default, PartialEq, Serialize, Deserialize)]
pub(super) struct Access {
    base: u64,
    rules: Vec<Rule>,
}

#[derive(PartialEq, Serialize, Deserialize)]
struct Rule {
    channel: MatadorId,
    allow: u64,
    deny: u64,
}

fn community() -> Mask {
    roles::BASIC.iter().fold(
        Mask::EMBED_LINKS
            | Mask::ATTACH_FILES
            | Mask::CREATE_INVITES
            | Mask::SHARE_SCREEN_AND_CAMERA,
        |bits, (flag, _, _)| bits | *flag,
    )
}

fn supported(mask: u64) -> bool {
    mask & !community().bits() == 0
}

/// Every bit Matador confirms, named for reviewers. Bit 12 has no confirmed
/// name in the platform and stays unknown on purpose.
pub(super) const KNOWN: [(Mask, &str, &str); 26] = [
    (Mask::ADMINISTRATOR, "Administrator", "Amministratore"),
    (Mask::MANAGE_SERVER, "Manage server", "Gestire il server"),
    (Mask::MANAGE_ROLES, "Manage roles", "Gestire i ruoli"),
    (Mask::MANAGE_CHANNELS, "Manage channels", "Gestire i canali"),
    (Mask::CREATE_INVITES, "Create invites", "Crea inviti"),
    (Mask::KICK_MEMBERS, "Kick members", "Espellere membri"),
    (Mask::BAN_MEMBERS, "Ban members", "Bannare membri"),
    (
        Mask::TIME_OUT_MEMBERS,
        "Time out members",
        "Silenziare membri",
    ),
    (Mask::VIEW_AUDIT_LOG, "View audit log", "Vedere il registro"),
    (
        Mask::MANAGE_WEBHOOKS,
        "Manage webhooks",
        "Gestire i webhook",
    ),
    (Mask::VIEW_CHANNELS, "View channels", "Vedere i canali"),
    (Mask::SEND_MESSAGES, "Send messages", "Scrivere messaggi"),
    (
        Mask::MANAGE_MESSAGES,
        "Manage messages",
        "Gestire i messaggi",
    ),
    (Mask::EMBED_LINKS, "Embed links", "Incorporare link"),
    (Mask::ATTACH_FILES, "Attach files", "Allegare file"),
    (Mask::READ_HISTORY, "Read history", "Leggere la cronologia"),
    (
        Mask::MENTION_EVERYONE,
        "Mention everyone",
        "Menzionare tutti",
    ),
    (Mask::ADD_REACTIONS, "Add reactions", "Aggiungere reazioni"),
    (Mask::USE_APP_COMMANDS, "Use commands", "Usare i comandi"),
    (Mask::CONNECT, "Join voice", "Entrare in vocale"),
    (Mask::SPEAK, "Speak", "Parlare"),
    (
        Mask::SHARE_SCREEN_AND_CAMERA,
        "Share screen and camera",
        "Condividere schermo e videocamera",
    ),
    (Mask::MUTE_MEMBERS, "Mute members", "Disattivare audio"),
    (Mask::MOVE_MEMBERS, "Move members", "Spostare membri"),
    (Mask::MANAGE_EVENTS, "Manage events", "Gestire gli eventi"),
    (
        Mask::MANAGE_NICKNAMES,
        "Manage nicknames",
        "Gestire i soprannomi",
    ),
];

/// Named flags for reviewers, including staff bits when they appear in deny
/// rules. Unknown bits keep the exact decimal fallback; the list is bounded
/// so it always fits the component limits.
pub(super) fn permissions(bits: u64) -> String {
    if bits == 0 {
        return tr("None", "Nessuno").into();
    }
    let known = KNOWN
        .iter()
        .fold(0u64, |mask, (flag, _, _)| mask | flag.bits());
    if bits & !known != 0 {
        return format!("{}: {bits}", tr("Permissions", "Permessi"));
    }
    let mut text = String::new();
    for (flag, en, it) in KNOWN {
        if bits & flag.bits() == 0 {
            continue;
        }
        let name = tr(en, it);
        if !text.is_empty() {
            text.push_str(", ");
        }
        text.push_str(name);
    }
    // Never hide permissions behind truncation: overlong lists fall back to
    // the exact decimal mask so reviewers see everything.
    if text.len() > 700 {
        return format!("{}: {bits}", tr("Permissions", "Permessi"));
    }
    text
}

/// Why a role cannot protect a community. Displayed to owners with named
/// flags and escaped channel names; never silently ignored.
#[derive(Clone, PartialEq)]
pub(super) enum AccessIssue {
    /// The role or the server evidence is missing or hidden.
    Missing,
    /// Unsupported bits in the base server permissions.
    UnsafeBase(u64),
    /// Unsupported allow bits in a channel rule.
    UnsafeChannel(MatadorId, u64),
    /// Channel overwrite evidence unavailable for a channel.
    MissingRules(MatadorId),
}

impl Access {
    pub(super) fn inspect(server: &ServerSnapshot, role: &MatadorId) -> Option<Self> {
        Self::check(server, role).ok()
    }

    pub(super) fn check(
        server: &ServerSnapshot,
        role: &MatadorId,
    ) -> std::result::Result<Self, AccessIssue> {
        let unsupported = |bits: u64| bits & !community().bits();
        let Some(base) = server
            .roles()
            .and_then(|roles| roles.get(role).copied().flatten())
        else {
            return Err(AccessIssue::Missing);
        };
        if !supported(base.bits()) {
            return Err(AccessIssue::UnsafeBase(unsupported(base.bits())));
        }
        let Some(channels) = server.channel_ids() else {
            return Err(AccessIssue::Missing);
        };
        let mut rules = Vec::new();
        for channel in channels {
            let Some(bits) = server.role_overwrite(channel, role) else {
                return Err(AccessIssue::MissingRules(channel.clone()));
            };
            if bits.allow == Mask::zero() && bits.deny == Mask::zero() {
                continue;
            }
            if !supported(bits.allow.bits()) {
                return Err(AccessIssue::UnsafeChannel(
                    channel.clone(),
                    unsupported(bits.allow.bits()),
                ));
            }
            rules.push(Rule {
                channel: channel.clone(),
                allow: bits.allow.bits(),
                deny: bits.deny.bits(),
            });
        }
        rules.sort_unstable_by(|a, b| a.channel.as_str().cmp(b.channel.as_str()));
        Ok(Self {
            base: base.bits(),
            rules,
        })
    }

    /// Owner-facing explanation of a rejection, with named offending flags.
    pub(super) fn diagnose(server: &ServerSnapshot, role: &MatadorId) -> Option<String> {
        let issue = match Self::check(server, role) {
            Ok(_) => return None,
            Err(issue) => issue,
        };
        let channel = |id: &MatadorId| {
            server
                .channel_description(id)
                .map(|c| format!("#{}", session::display(&c.name)))
                .unwrap_or_else(|| format!("ID {}", id.as_str()))
        };
        Some(match issue {
            AccessIssue::Missing => tr(
                "Role or server data missing. Check the Server members toggle and refresh.",
                "Ruolo o dati del server mancanti. Controlla Membri del server e aggiorna.",
            )
            .into(),
            AccessIssue::UnsafeBase(bits) => format!(
                "{}: {}",
                tr(
                    "Unsupported server permissions",
                    "Permessi del server non supportati"
                ),
                permissions(bits)
            ),
            AccessIssue::UnsafeChannel(id, bits) => format!(
                "{} · {}: {}",
                tr(
                    "Unsupported channel grant",
                    "Concessione non supportata nel canale"
                ),
                channel(&id),
                permissions(bits)
            ),
            AccessIssue::MissingRules(id) => format!(
                "{} · {}",
                tr(
                    "Channel rules unavailable",
                    "Regole del canale non disponibili"
                ),
                channel(&id)
            ),
        })
    }

    pub(super) fn summary(&self) -> String {
        if self.base == 0 && self.rules.is_empty() {
            return tr(
                "No additional permissions or channel rules.",
                "Nessun permesso o regola di canale aggiuntiva.",
            )
            .into();
        }
        format!(
            "{}: {}\n{}: {}",
            tr("Server permissions", "Permessi del server"),
            permissions(self.base),
            tr("Channel rules", "Regole dei canali"),
            self.rules.len()
        )
    }
}

fn hidden(server: &ServerSnapshot, scope: &Scope, channel: &MatadorId) -> bool {
    MatadorId::parse(scope.server.as_str())
        .ok()
        .and_then(|id| server.role_overwrite(channel, &id))
        .is_some_and(|bits| bits.deny.contains(Mask::VIEW_CHANNELS))
}

pub(super) fn entry_channel(server: &ServerSnapshot, scope: &Scope, channel: &MatadorId) -> bool {
    server.text_channels().contains_key(channel)
        && !hidden(server, scope, channel)
        && !server
            .channel_description(channel)
            .and_then(|c| c.parent_id.as_ref())
            .is_some_and(|parent| hidden(server, scope, parent))
}

pub(super) fn title() -> &'static str {
    tr("Channel access", "Accesso ai canali")
}

fn back() -> Button {
    ui::button("verify:settings", tr("Back", "Indietro"))
}

pub(super) fn entry_hint() -> &'static str {
    tr(
        "Choose a public text channel. Check View channels for @everyone in the channel and category.",
        "Scegli un canale di testo pubblico. Controlla Vedere i canali per @everyone nel canale e nella categoria.",
    )
}

pub(super) fn blocked_entry() -> Reply {
    ui::note(title(), entry_hint()).with_button(back())
}

pub(super) fn guide() -> Reply {
    ui::private(Card::new().title(title())
        .text(tr(
            "In Matador, keep the welcome, rules and verification channels public. Give me Manage roles and place Member below my role.",
            "Su Matador lascia pubblici i canali di benvenuto, regole e verifica. Assegnami Gestisci ruoli e metti Member sotto il mio ruolo.",
        ))
        .field(tr("Before verification", "Prima della verifica"), tr(
            "In each community channel, deny View channels to @everyone and allow it for Member. Keep staff channels private.",
            "In ogni canale della community nega Vedere i canali a @everyone e consentilo a Member. Lascia privati i canali dello staff.",
        ))
        .field(tr("After verification", "Dopo la verifica"), tr(
            "I assign the role, not the channel rules. Confirm Member, publish in the public channel and test with a new account.",
            "Assegno il ruolo, non modifico i canali. Conferma Member, pubblica nel canale pubblico e prova con un nuovo account.",
        ))).with_button(back())
}

pub(in crate::app::guard) struct Page {
    policy: Policy,
    offset: usize,
}

/// One group of page rules sharing the exact same grant shape, in
/// first-seen order. Channels are display names; missing or ambiguous ones
/// carry the ID instead.
struct RuleGroup {
    allow: u64,
    deny: u64,
    hidden: Option<bool>,
    channels: Vec<String>,
}

impl RuleGroup {
    fn key(&self) -> (u64, u64, Option<bool>) {
        (self.allow, self.deny, self.hidden)
    }

    fn text(&self) -> String {
        let mut lines = Vec::new();
        if self.allow != 0 {
            lines.push(format!(
                "{}: {}",
                tr("Allow", "Consenti"),
                permissions(self.allow)
            ));
        }
        if self.deny != 0 {
            lines.push(format!(
                "{}: {}",
                tr("Deny", "Nega"),
                permissions(self.deny)
            ));
        }
        match self.hidden {
            Some(true) => lines.push(format!(
                "@everyone: − {}",
                permissions(Mask::VIEW_CHANNELS.bits())
            )),
            Some(false) => lines.push(
                tr(
                    "Check visibility for @everyone.",
                    "Controlla la visibilità per @everyone.",
                )
                .into(),
            ),
            None => {}
        }
        lines.join(
            "
",
        )
    }
}

impl Guard {
    pub(super) async fn next_rules(&self, ctx: &Context, scope: &Scope, id: &str) -> Result<Reply> {
        if ctx.kind() != Some(InteractionKind::Button) {
            return Ok(session::stale());
        }
        let Some(Review::VerifyPage(page)) = self.pending.take(scope, id).await else {
            return Ok(session::stale());
        };
        if !self.valid_role(scope, &page.policy).await? {
            return Ok(session::stale());
        }
        Ok(self
            .review_rules(ctx, scope, page.policy, page.offset)
            .await)
    }

    pub(super) async fn review_rules(
        &self,
        ctx: &Context,
        scope: &Scope,
        policy: Policy,
        offset: usize,
    ) -> Reply {
        const SIZE: usize = 5;
        let (Some(server), Some(_)) = (self.snapshot(scope), &policy.role) else {
            return session::stale();
        };
        let rules = &policy.access.rules;
        let page: Vec<&Rule> = rules.iter().skip(offset).take(SIZE).collect();
        // Names repeat across the page only when ambiguous; those carry the
        // numeric ID. Missing evidence never shows a fabricated name.
        // Duplicates are judged across the whole server, not just this page:
        // a name repeated anywhere can never stand alone without its ID.
        let mut counts = std::collections::HashMap::<String, usize>::new();
        if let Some(ids) = server.channel_ids() {
            for id in ids {
                if let Some(c) = server.channel_description(id) {
                    *counts.entry(session::display(&c.name)).or_default() += 1;
                }
            }
        }
        let raw: Vec<Option<String>> = page
            .iter()
            .map(|rule| {
                server
                    .channel_description(&rule.channel)
                    .map(|c| session::display(&c.name))
            })
            .collect();
        let mut groups: Vec<RuleGroup> = Vec::new();
        for (rule, name) in page.iter().zip(&raw) {
            let label = match name {
                Some(name)
                    if counts.get(name) == Some(&1)
                        && !name.trim().is_empty()
                        && name.len() <= 24 =>
                {
                    format!("#{name}")
                }
                Some(name) if !name.trim().is_empty() => format!("#{name} · {}", rule.channel),
                _ => format!("ID {}", rule.channel),
            };
            let hidden_for_all = (rule.allow & Mask::VIEW_CHANNELS.bits() != 0)
                .then(|| hidden(&server, scope, &rule.channel));
            let key = (rule.allow, rule.deny, hidden_for_all);
            match groups.iter_mut().find(|group| group.key() == key) {
                Some(group) => group.channels.push(label),
                None => groups.push(RuleGroup {
                    allow: rule.allow,
                    deny: rule.deny,
                    hidden: hidden_for_all,
                    channels: vec![label],
                }),
            }
        }
        let mut card = Card::new()
            .title(tr("Verification role", "Ruolo di verifica"))
            .text(format!(
                "{}: {}",
                tr("After verification", "Dopo la verifica"),
                session::display(&policy.name)
            ));
        if policy.access.base == 0 && rules.is_empty() {
            card = card.field(
                title(),
                tr(
                    "No additional permissions or channel rules.",
                    "Nessun permesso o regola di canale aggiuntiva.",
                ),
            );
        } else {
            card = card.field(
                tr("Server permissions", "Permessi del server"),
                permissions(policy.access.base),
            );
            for group in &groups {
                card = card.field(group.channels.join(", "), group.text());
            }
            let pages = rules.len().div_ceil(SIZE).max(1);
            card = card.footer(format!(
                "{}: {} · {} {}/{}",
                tr("Channel rules", "Regole dei canali"),
                rules.len(),
                tr("Page", "Pagina"),
                offset / SIZE + 1,
                pages
            ));
        }
        if (!rules.is_empty() || policy.access.base != 0) && offset + SIZE >= rules.len() {
            card = card.field(
                tr("Caution", "Attenzione"),
                tr(
                    "Verified members gain these permissions. Keep staff channels private.",
                    "Chi supera la verifica ottiene questi permessi. Mantieni privati i canali dello staff.",
                ),
            );
        }
        let reply = ui::private(
            ui::illustrated(card, self.settings.roles_art.as_deref())
                .expect("validated roles picture"),
        );
        let reply = if offset + SIZE < rules.len() {
            let page = Page {
                policy,
                offset: offset + SIZE,
            };
            if !self
                .pending
                .offer(scope, ctx, Review::VerifyPage(page))
                .await
            {
                return session::stale();
            }
            reply.with_button(back()).with_button(ui::primary(
                &format!("verify:next:{}", ctx.interaction_id()),
                tr("Next", "Avanti"),
            ))
        } else {
            self.review(
                ctx,
                scope,
                Review::Verify(Change {
                    policy,
                    publish: None,
                }),
                reply,
            )
            .await
        };
        self.settings.navigation.private_page(ctx, reply)
    }
}
