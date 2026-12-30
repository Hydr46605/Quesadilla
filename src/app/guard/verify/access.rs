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

fn supported(mask: u64) -> bool {
    let allowed = roles::BASIC.iter().fold(
        Mask::EMBED_LINKS | Mask::ATTACH_FILES,
        |bits, (flag, _, _)| bits | *flag,
    );
    mask & !allowed.bits() == 0
}

fn permissions(bits: u64) -> String {
    if bits == 0 {
        return tr("None", "Nessuno").into();
    }
    let mut names: Vec<_> = roles::BASIC
        .iter()
        .filter(|(flag, _, _)| bits & flag.bits() != 0)
        .map(|(_, en, it)| tr(en, it))
        .collect();
    if bits & Mask::EMBED_LINKS.bits() != 0 {
        names.push(tr("Embed links", "Incorporare link"));
    }
    if bits & Mask::ATTACH_FILES.bits() != 0 {
        names.push(tr("Attach files", "Allegare file"));
    }
    if supported(bits) {
        names.join(", ")
    } else {
        // Denies can also include staff or unknown flags. Never omit them.
        format!("{}: {bits}", tr("Permissions", "Permessi"))
    }
}

impl Access {
    pub(super) fn inspect(server: &ServerSnapshot, role: &MatadorId) -> Option<Self> {
        let base = (*server.roles()?.get(role)?)?.bits();
        if !supported(base) {
            return None;
        }
        let mut rules = Vec::new();
        for channel in server.channel_ids()? {
            let bits = server.role_overwrite(channel, role)?;
            if bits.allow == Mask::zero() && bits.deny == Mask::zero() {
                continue;
            }
            if !supported(bits.allow.bits()) {
                return None;
            }
            rules.push(Rule {
                channel: channel.clone(),
                allow: bits.allow.bits(),
                deny: bits.deny.bits(),
            });
        }
        rules.sort_unstable_by(|a, b| a.channel.as_str().cmp(b.channel.as_str()));
        Some(Self { base, rules })
    }

    pub(super) fn summary(&self) -> String {
        if self.base == 0 && self.rules.is_empty() {
            return tr(
                "Role only. No channel access granted.",
                "Solo ruolo. Non concede accesso ai canali.",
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
        let (Some(server), Some(role)) = (self.snapshot(scope), &policy.role) else {
            return session::stale();
        };
        let mut card = Card::new()
            .title(tr("Verification role", "Ruolo di verifica"))
            .text(role_name(&server, role))
            .field(title(), policy.access.summary());
        let rules = &policy.access.rules;
        for rule in rules.iter().skip(offset).take(SIZE) {
            let name = server
                .channel_description(&rule.channel)
                .map(|c| {
                    format!(
                        "#{} · ",
                        session::display(&c.name)
                            .chars()
                            .take(40)
                            .collect::<String>()
                    )
                })
                .unwrap_or_default();
            let mut flags = format!("+ {}", permissions(rule.allow));
            if rule.deny != 0 {
                flags.push_str(&format!("\n− {}", permissions(rule.deny)));
            }
            if rule.allow & Mask::VIEW_CHANNELS.bits() != 0 {
                if hidden(&server, scope, &rule.channel) {
                    flags.push_str(&format!(
                        "\n@everyone: − {}",
                        permissions(Mask::VIEW_CHANNELS.bits())
                    ));
                } else {
                    flags.push_str(tr(
                        "\nCheck visibility for @everyone.",
                        "\nControlla la visibilità per @everyone.",
                    ));
                }
            }
            card = card.field(format!("{name}{}", rule.channel), flags);
        }
        if !rules.is_empty() || policy.access.base != 0 {
            card = card.footer(tr(
                "Anyone who passes can get these permissions. Check staff channels. Changing rules requires a new review.",
                "Chi supera la verifica può ottenere questi permessi. Controlla i canali dello staff. Se cambi le regole, riconferma il ruolo.",
            ));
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
        self.settings.navigation.show(ctx, reply)
    }
}
