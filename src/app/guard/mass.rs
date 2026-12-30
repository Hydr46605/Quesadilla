use std::collections::HashSet;

use tokio::time::Instant;
use torero::commands::PermissionMask as Mask;
use torero::components::Card;

use super::*;

pub(super) struct Batch {
    op: Power,
    role: Option<(MatadorId, String)>,
    targets: Vec<(MatadorId, String)>,
    reason: String,
    revision: i64,
    expires: Instant,
    nonce: MatadorId,
}

fn selection(raw: &str) -> Option<Vec<MatadorId>> {
    let mut seen = HashSet::new();
    let mut list = Vec::new();
    for item in raw.split([',', '，', '、', '\n']).map(str::trim) {
        if item.starts_with('0') || !seen.insert(item) || seen.len() > 10 {
            return None;
        }
        list.push(MatadorId::parse(item).ok()?);
    }
    Some(list)
}

fn highest(server: &ServerSnapshot, person: &MatadorId) -> Option<i64> {
    server
        .member_roles(person)?
        .iter()
        .try_fold(0, |top, id| Some(top.max(server.role_position(id)?)))
}

fn invalid() -> Reply {
    ui::note(
        tr("Check the request", "Controlla la richiesta"),
        tr(
            "Use 1–10 distinct IDs, a reason and a lower, unprivileged role for role changes. Protected targets stop the batch.",
            "Usa 1–10 ID distinti, un motivo e un ruolo inferiore senza privilegi per le modifiche. Un destinatario protetto ferma il gruppo.",
        ),
    )
}

struct Evidence<'a> {
    server: &'a ServerSnapshot,
    scope: &'a Scope,
    graph: &'a Graph,
    bot: MatadorId,
    ceiling: i64,
}

impl<'a> Evidence<'a> {
    fn new(
        server: &'a ServerSnapshot,
        scope: &'a Scope,
        graph: &'a Graph,
        bot: MatadorId,
        op: Power,
    ) -> Option<Self> {
        let bits = server.listed_role_bits(&bot)?;
        if !bits.contains(op.mask()) && !bits.contains(Mask::ADMINISTRATOR) {
            return None;
        }
        let ceiling = highest(server, &scope.person)?.min(highest(server, &bot)?);
        Some(Self {
            server,
            scope,
            graph,
            bot,
            ceiling,
        })
    }

    fn role(&self, role: &MatadorId) -> Option<String> {
        let s = self.server;
        if role.as_str() == self.scope.server.as_str()
            || self.graph.protected(role)
            || s.role_has_overwrites(role)?
            || s.role_position(role)? <= 0
            || s.role_position(role)? >= self.ceiling
            || s.roles()?.get(role)?.as_ref()?.bits() != 0
            || s.member_roles(&self.bot)?.contains(role)
            || matches!(
                s.role_name(role)?.to_lowercase().as_str(),
                "everyone" | "@everyone"
            )
        {
            return None;
        }
        Some(role_name(s, role))
    }

    fn target(&self, id: &MatadorId, op: Power, role: Option<&MatadorId>) -> Option<String> {
        let s = self.server;
        if id == &self.scope.person || id == s.owner_id()? || id == &self.bot {
            return None;
        }
        if op == Power::Unban {
            return (!s.members()?.contains_key(id)).then(|| format!("ID {id}"));
        }
        if s.member_is_bot(id) != Some(false) || highest(s, id)? >= self.ceiling {
            return None;
        }
        let protected = Mask::ADMINISTRATOR
            | Mask::MANAGE_SERVER
            | Mask::MANAGE_ROLES
            | Mask::KICK_MEMBERS
            | Mask::BAN_MEMBERS
            | Mask::TIME_OUT_MEMBERS
            | Mask::VIEW_AUDIT_LOG
            | Mask::MANAGE_WEBHOOKS
            | Mask::MANAGE_MESSAGES
            | Mask::MANAGE_CHANNELS;
        let held = s.member_roles(id)?;
        if (s.listed_role_bits(id)? & protected).bits() != 0
            || held.iter().any(|r| self.graph.protected(r))
            || role.is_some_and(|r| held.contains(r) == (op == Power::Add))
        {
            return None;
        }
        let user = session::display(s.username(id)?);
        Some(format!(
            "{} · {id}",
            user.chars().take(32).collect::<String>()
        ))
    }
}

impl Guard {
    pub(super) async fn mass(&self, ctx: &Context, scope: &Scope, g: &Graph) -> Result<Reply> {
        let op = match ctx.text_option("action") {
            Some("add") => Power::Add,
            Some("remove") => Power::Remove,
            Some("ban") => Power::Ban,
            Some("kick") => Power::Kick,
            Some("unban") => Power::Unban,
            _ => return Ok(invalid()),
        };
        if !g.allows(&self.settings, ctx.ids(), op) {
            return Ok(session::denied());
        }
        let (Some(server), Some(bot), Some(reason), Some(members), Ok(role)) = (
            self.snapshot(scope),
            self.settings.admins.directory.bot_id(),
            session::input(ctx, "reason", 180),
            session::input(ctx, "members", 300).and_then(selection),
            ctx.matador_id_option("role"),
        ) else {
            return Ok(invalid());
        };
        let Some(e) = Evidence::new(&server, scope, g, bot, op) else {
            return Ok(session::denied());
        };
        if role.is_some() != matches!(op, Power::Add | Power::Remove) {
            return Ok(invalid());
        }
        let role = if let Some(role) = role {
            let Some(name) = e.role(&role) else {
                return Ok(invalid());
            };
            if verify::reserved(&self.pool, &scope.server, &role).await?
                || crate::app::tickets::staff_role_reserved(&self.pool, &scope.server, &role)
                    .await?
            {
                return Ok(invalid());
            }
            Some((role, name))
        } else {
            None
        };
        let mut targets = Vec::new();
        for id in members {
            if self
                .settings
                .admins
                .assignees(&scope.server)
                .any(|admin| admin == id.as_str())
            {
                return Ok(invalid());
            }
            let Some(label) = e.target(&id, op, role.as_ref().map(|r| &r.0)) else {
                return Ok(invalid());
            };
            targets.push((id, label));
        }
        let mut card = Card::new()
            .title(format!("{} · {}", op.label(), targets.len()))
            .text(
                targets
                    .iter()
                    .map(|t| t.1.as_str())
                    .collect::<Vec<_>>()
                    .join("\n"),
            )
            .field(tr("Server ID", "ID server"), scope.server.as_str())
            .field(
                tr("Private reason", "Motivo riservato"),
                session::display(reason),
            )
            .footer(tr(
                "Confirm within 30 seconds.",
                "Conferma entro 30 secondi.",
            ));
        if let Some((_, name)) = &role {
            card = card.field(tr("Role", "Ruolo"), name)
        }
        let batch = Batch {
            op,
            targets,
            reason: reason.into(),
            role,
            revision: g.revision,
            expires: Instant::now() + Duration::from_secs(30),
            nonce: ctx.interaction_id().clone(),
        };
        Ok(self
            .review(ctx, scope, Review::Mass(batch), ui::private(card))
            .await)
    }

    async fn valid(
        &self,
        ctx: &Context,
        scope: &Scope,
        batch: &Batch,
        remaining: &[(MatadorId, String)],
    ) -> Result<bool> {
        if let Some((id, _)) = &batch.role
            && (verify::reserved(&self.pool, &scope.server, id).await?
                || (batch.op == Power::Add && frozen(&self.pool, &scope.server).await?))
        {
            return Ok(false);
        }
        let g = Graph::load(&self.pool, &scope.server).await?;
        if g.revision != batch.revision
            || !g.allows(&self.settings, ctx.ids(), batch.op)
            || batch.expires <= Instant::now()
        {
            return Ok(false);
        }
        let (Some(server), Some(bot)) = (
            self.snapshot(scope),
            self.settings.admins.directory.bot_id(),
        ) else {
            return Ok(false);
        };
        let Some(e) = Evidence::new(&server, scope, &g, bot, batch.op) else {
            return Ok(false);
        };
        if batch
            .role
            .as_ref()
            .is_some_and(|(id, name)| e.role(id).as_ref() != Some(name))
        {
            return Ok(false);
        }
        if let Some((id, _)) = &batch.role
            && crate::app::tickets::staff_role_reserved(&self.pool, &scope.server, id).await?
        {
            return Ok(false);
        }
        Ok(remaining.iter().all(|(id, label)| {
            e.target(id, batch.op, batch.role.as_ref().map(|r| &r.0))
                .as_ref()
                == Some(label)
        }))
    }

    pub(super) async fn apply_mass(
        &self,
        ctx: &Context,
        scope: &Scope,
        batch: Batch,
    ) -> Result<Reply> {
        if !self.valid(ctx, scope, &batch, &batch.targets).await? {
            return Ok(session::stale());
        }
        let deadline = Instant::now() + Duration::from_millis(2350);
        let mut lines = Vec::new();
        let op = format!(
            "mass.{}{}",
            batch.op.key(),
            batch
                .role
                .as_ref()
                .map_or(String::new(), |r| format!(":{}", r.0))
        );
        for (i, (id, label)) in batch.targets.iter().enumerate() {
            if Instant::now() + Duration::from_millis(150) > deadline {
                break;
            }
            let nonce = batch.nonce.as_str();
            if !audit::reserve(&self.pool, scope, nonce, &op, id.as_str(), &batch.reason).await? {
                break;
            }
            let status = if !self.valid(ctx, scope, &batch, &batch.targets[i..]).await? {
                "blocked"
            } else {
                let server = self.client.server(&scope.server);
                let member = server.member(id.clone());
                let request = async {
                    match (batch.op, &batch.role) {
                        (Power::Kick, None) => member.kick().await,
                        (Power::Ban, None) => member.ban().await,
                        (Power::Unban, None) => member.unban().await,
                        (Power::Add, Some((role, _))) => member.grant_role(role).await,
                        (Power::Remove, Some((role, _))) => member.revoke_role(role).await,
                        _ => Err(torero::Error::InvalidInput("invalid mass action")),
                    }
                };
                tokio::time::timeout_at(deadline, request)
                    .await
                    .map_or("unknown", audit::outcome)
            };
            audit::finish(&self.pool, &scope.server, nonce, id.as_str(), status).await?;
            if status == "ok" {
                let kind = match batch.op {
                    Power::Add => Event::Add,
                    Power::Remove => Event::Remove,
                    Power::Kick => Event::Kick,
                    Power::Ban => Event::Ban,
                    Power::Unban => Event::Unban,
                    _ => return Ok(session::stale()),
                };
                self.settings.logbook.staff_mass(
                    scope,
                    kind,
                    id,
                    batch.role.as_ref().map(|(role, _)| role),
                );
            }
            lines.push(format!("{label} · {}", audit::label(status)));
            if status != "ok" {
                break;
            }
        }
        for (_, label) in batch.targets.iter().skip(lines.len()) {
            lines.push(format!("{label} · {}", audit::label("blocked")))
        }
        Ok(ui::note(batch.op.label(), &lines.join("\n")).update())
    }
}

#[test]
fn bulk_ids_are_explicit_and_bounded() {
    for s in [
        "",
        "all",
        "@everyone",
        "1,1",
        "02",
        "1,,2",
        "1,2,3,4,5,6,7,8,9,10,11",
    ] {
        assert!(selection(s).is_none())
    }
    assert_eq!(selection("1，2, 3").unwrap().len(), 3);
}
