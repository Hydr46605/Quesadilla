use torero::commands::PermissionMask as Mask;
use torero::components::Card;
use torero::resources::RolePatch;

use super::*;

#[derive(PartialEq)]
pub(super) struct Change {
    role: MatadorId,
    before: Mask,
    after: Mask,
    release: Option<String>,
    revision: i64,
}

fn base(server: &ServerSnapshot, id: &ServerId) -> Option<(MatadorId, Mask)> {
    let role = MatadorId::parse(id.as_str()).ok()?;
    if server.role_position(&role)? != 0
        || !matches!(
            server.role_name(&role)?.to_lowercase().as_str(),
            "everyone" | "@everyone"
        )
    {
        return None;
    }
    let bits = (*server.roles()?.get(&role)?)?;
    (!bits.contains(Mask::ADMINISTRATOR)).then_some((role, bits))
}

fn restricted(before: Mask) -> Mask {
    Mask::from_bits(before.bits() & !(Mask::SEND_MESSAGES | Mask::CREATE_INVITES).bits())
}

fn mismatch() -> Reply {
    ui::note(
        "Lockdown",
        tr(
            "Check the base role in Matador. Missing or changed permissions cannot be overwritten.",
            "Controlla il ruolo predefinito su Matador. Non sovrascrivo permessi mancanti o modificati.",
        ),
    )
}

impl Guard {
    async fn change(&self, scope: &Scope, graph: &Graph) -> Result<Option<Change>> {
        let saved = sqlx::query_as::<_, (String, String, String, String, String)>(
            "SELECT role_id,original,restricted,phase,event_id FROM guard_locks WHERE server_id=$1",
        )
        .bind(scope.server.as_str())
        .fetch_optional(&self.pool)
        .await?;
        let Some((role, before)) = self.snapshot(scope).and_then(|s| base(&s, &scope.server))
        else {
            return Ok(None);
        };
        let (after, release) = if let Some((id, original, locked, phase, event)) = saved {
            let Ok(original) = Mask::parse(&original) else {
                return Ok(None);
            };
            if id != role.as_str()
                || locked != before.bits().to_string()
                || restricted(original) != before
                || original.contains(Mask::ADMINISTRATOR)
                || phase != "locked"
            {
                return Ok(None);
            }
            (original, Some(event))
        } else {
            (restricted(before), None)
        };
        Ok((before != after).then_some(Change {
            role,
            before,
            after,
            release,
            revision: graph.revision,
        }))
    }

    pub(super) async fn lockdown(&self, ctx: &Context, scope: &Scope, g: &Graph) -> Result<Reply> {
        if !g.allows(&self.settings, ctx.ids(), Power::Lock) {
            return Ok(session::denied());
        }
        let Some(change) = self.change(scope, g).await? else {
            return Ok(mismatch());
        };
        let text = if change.release.is_some() {
            tr(
                "Restore the saved base permissions.",
                "Ripristina i permessi predefiniti salvati.",
            )
        } else {
            tr(
                "Remove posting and invites from the base role. Other roles and channel rules may still allow them.",
                "Rimuovi messaggi e inviti dal ruolo predefinito. Altri ruoli e regole dei canali potrebbero ancora consentirli.",
            )
        };
        let card = Card::new()
            .title("Lockdown")
            .text(text)
            .field(tr("Server ID", "ID server"), scope.server.as_str())
            .field(
                tr("Role", "Ruolo"),
                format!(
                    "{} · {} → {}",
                    change.role,
                    change.before.bits(),
                    change.after.bits()
                ),
            );
        Ok(self
            .review(ctx, scope, Review::Lock(change), ui::private(card))
            .await)
    }

    pub(super) async fn apply_lock(
        &self,
        ctx: &Context,
        scope: &Scope,
        change: Change,
    ) -> Result<Reply> {
        let id = scope.server.as_str();
        let event = ctx.interaction_id().as_str();
        let graph = Graph::load(&self.pool, &scope.server).await?;
        if !graph.allows(&self.settings, ctx.ids(), Power::Lock)
            || self.change(scope, &graph).await?.as_ref() != Some(&change)
        {
            return Ok(session::stale());
        }
        let op = if change.release.is_some() {
            "unlock"
        } else {
            "lock"
        };
        let mut tx = self.pool.begin().await?;
        let claim = if let Some(previous) = &change.release {
            sqlx::query("UPDATE guard_locks SET phase='releasing',event_id=$1 WHERE server_id=$2 AND phase='locked' AND event_id=$3")
                .bind(event).bind(id).bind(previous).execute(&mut *tx).await?
        } else {
            sqlx::query(
                "INSERT INTO guard_locks(server_id,role_id,original,restricted,phase,event_id)
                VALUES($1,$2,$3,$4,'locking',$5) ON CONFLICT DO NOTHING",
            )
            .bind(id)
            .bind(change.role.as_str())
            .bind(change.before.bits().to_string())
            .bind(change.after.bits().to_string())
            .bind(event)
            .execute(&mut *tx)
            .await?
        };
        if claim.rows_affected() != 1 {
            return Ok(session::stale());
        }
        audit::record(
            &mut tx,
            scope,
            ctx,
            op,
            change.role.as_str(),
            &format!("{} → {}", change.before.bits(), change.after.bits()),
        )
        .await?;
        sqlx::query("UPDATE guard_log SET outcome='unknown' WHERE server_id=$1 AND event_id=$2")
            .bind(id)
            .bind(event)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        let latest = Graph::load(&self.pool, &scope.server).await?;
        let status = if latest.revision != change.revision
            || !latest.allows(&self.settings, ctx.ids(), Power::Lock)
            || self.snapshot(scope).and_then(|s| base(&s, &scope.server))
                != Some((change.role.clone(), change.before))
        {
            "blocked"
        } else {
            let patch = RolePatch {
                permissions: Some(change.after),
                ..Default::default()
            };
            audit::outcome(
                self.client
                    .server(&scope.server)
                    .edit_role(&change.role, &patch)
                    .await,
            )
        };
        if status != "unknown" {
            let statement = if (status == "ok") == change.release.is_some() {
                "DELETE FROM guard_locks WHERE server_id=$1 AND event_id=$2"
            } else {
                "UPDATE guard_locks SET phase='locked' WHERE server_id=$1 AND event_id=$2"
            };
            sqlx::query(statement)
                .bind(id)
                .bind(event)
                .execute(&self.pool)
                .await?;
        }
        audit::finish(
            &self.pool,
            &scope.server,
            event,
            change.role.as_str(),
            status,
        )
        .await?;
        if status == "ok" {
            self.settings
                .logbook
                .staff(scope, Event::Lock, Some(&change.role), op);
        }
        Ok(ui::note("Lockdown", audit::label(status))
            .with_button(ui::button("guard", tr("Security", "Sicurezza")))
            .update())
    }
}

#[test]
fn preserves_other_bits_including_unknown_permissions() {
    let preserve = Mask::VIEW_CHANNELS | Mask::from_bits(1 << 42);
    assert_eq!(
        restricted(preserve | Mask::SEND_MESSAGES | Mask::CREATE_INVITES),
        preserve
    );
}
