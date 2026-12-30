use sqlx::{Any, Transaction};
use torero::components::Card;

use super::*;

pub(super) async fn record(
    tx: &mut Transaction<'_, Any>,
    scope: &Scope,
    ctx: &Context,
    operation: &str,
    target: &str,
    reason: &str,
) -> Result<()> {
    sqlx::query(
        "INSERT INTO guard_log(server_id,event_id,actor,operation,target,reason,outcome,created_at)
        VALUES($1,$2,$3,$4,$5,$6,'ok',$7)",
    )
    .bind(scope.server.as_str())
    .bind(ctx.interaction_id().as_str())
    .bind(scope.person.as_str())
    .bind(operation)
    .bind(target)
    .bind(reason)
    .bind(session::now())
    .execute(&mut **tx)
    .await?;
    Ok(())
}

pub(super) async fn reserve(
    pool: &AnyPool,
    scope: &Scope,
    id: &str,
    operation: &str,
    target: &str,
    reason: &str,
) -> Result<bool> {
    let inserted = sqlx::query(
        "INSERT INTO guard_log(server_id,event_id,actor,operation,target,reason,outcome,created_at)
        VALUES($1,$2,$3,$4,$5,$6,'unknown',$7) ON CONFLICT DO NOTHING",
    )
    .bind(scope.server.as_str())
    .bind(id)
    .bind(scope.person.as_str())
    .bind(operation)
    .bind(target)
    .bind(reason)
    .bind(session::now())
    .execute(pool)
    .await?;
    Ok(inserted.rows_affected() == 1)
}

pub(super) async fn finish(
    pool: &AnyPool,
    server: &ServerId,
    id: &str,
    target: &str,
    state: &str,
) -> Result<()> {
    sqlx::query("UPDATE guard_log SET outcome=$1 WHERE server_id=$2 AND event_id=$3 AND target=$4")
        .bind(state)
        .bind(server.as_str())
        .bind(id)
        .bind(target)
        .execute(pool)
        .await?;
    Ok(())
}

pub(super) fn outcome(result: torero::Result<()>) -> &'static str {
    match result {
        Ok(()) => "ok",
        Err(torero::Error::MatadorApi {
            status: 400 | 401 | 403 | 404 | 409 | 422 | 429,
            ..
        }) => "refused",
        Err(_) => "unknown",
    }
}

pub(super) fn label(state: &str) -> &'static str {
    match state {
        "ok" => tr("Confirmed", "Confermato"),
        "refused" => tr("Refused", "Rifiutato"),
        "blocked" => tr("Skipped", "Saltato"),
        _ => tr("Unconfirmed", "Non confermato"),
    }
}

impl Guard {
    pub(super) async fn log(&self, scope: &Scope, arg: &str) -> Result<Reply> {
        let Ok(page) = arg[4..].parse::<u16>() else {
            return Ok(session::stale());
        };
        let rows=sqlx::query_as::<_,(String,String,String,String,String,i64)>(
            "SELECT actor,operation,target,reason,outcome,created_at FROM (
                SELECT actor,operation,target,reason,outcome,created_at,event_id FROM guard_log WHERE server_id=$1
                UNION ALL SELECT actor,operation,target,reason,CASE WHEN confirmed=1 THEN 'ok' ELSE 'unknown' END,
                    created_at,action_id FROM moderation_actions WHERE server_id=$1
            ) AS events ORDER BY created_at DESC,event_id DESC,target LIMIT 6 OFFSET $2")
            .bind(scope.server.as_str()).bind(i64::from(page)*5).fetch_all(&self.pool).await?;
        let mut card = Card::new().title(tr("Security log", "Registro sicurezza"));
        if rows.is_empty() {
            card = card.text(tr(
                "No actions recorded.",
                "Nessun provvedimento registrato.",
            ))
        }
        for (actor, op, target, reason, state, at) in rows.iter().take(5) {
            let reason = session::display(reason);
            card = card.field(
                format!("{op} · {}", label(state)),
                format!("{actor} → {target} · {}\n{reason}", session::age(*at)),
            );
        }
        let mut reply = ui::private(card);
        if page > 0 {
            reply = reply.with_button(ui::button(
                &format!("guard:log:{}", page - 1),
                tr("Newer", "Più recenti"),
            ))
        }
        if rows.len() > 5 && page < u16::MAX {
            reply = reply.with_button(ui::button(
                &format!("guard:log:{}", page + 1),
                tr("Older", "Meno recenti"),
            ))
        }
        Ok(reply
            .with_button(ui::button("guard", tr("Security", "Sicurezza")))
            .update())
    }
}
