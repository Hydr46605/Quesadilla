use torero::components::{Card, Menu, MenuChoice};
use torero::events::{InteractionKind, MemberEvent};

use super::*;

pub(crate) async fn frozen(pool: &AnyPool, id: &ServerId) -> Result<bool> {
    let until =
        sqlx::query_scalar::<_, i64>("SELECT until_time FROM raid_policy WHERE server_id=$1")
            .bind(id.as_str())
            .fetch_optional(pool)
            .await?;
    Ok(until.is_some_and(|v| v > session::now()))
}

pub(crate) async fn on_join(
    pool: &AnyPool,
    member: &MemberEvent,
    queued: Duration,
    logs: &crate::app::logbook::Logbook,
) -> Result<bool> {
    let arrival = session::now().saturating_sub(queued.as_secs() as i64);
    observe(pool, &member.server_id, &member.user_id, arrival, logs).await
}

async fn observe(
    pool: &AnyPool,
    server: &ServerId,
    person: &MatadorId,
    now: i64,
    logs: &crate::app::logbook::Logbook,
) -> Result<bool> {
    let id = server.as_str();
    // Most servers do not opt in. Avoid acquiring a SQLite writer for every join.
    let enabled = sqlx::query_scalar::<_, i64>(
        "SELECT threshold FROM raid_policy WHERE server_id=$1 AND threshold>0",
    )
    .bind(id)
    .fetch_optional(pool)
    .await?;
    if enabled.is_none() {
        return Ok(false);
    }
    let mut tx = pool.begin().await?;
    let row=sqlx::query_as::<_,(i64,i64)>("UPDATE raid_policy SET threshold=threshold WHERE server_id=$1 AND threshold>0 RETURNING threshold,until_time")
        .bind(id).fetch_optional(&mut *tx).await?;
    let Some((limit, until)) = row else {
        return Ok(false);
    };
    if until > now {
        return Ok(true);
    }
    sqlx::query("DELETE FROM raid_joins WHERE server_id=$1 AND seen<=$2")
        .bind(id)
        .bind(now - 20)
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT INTO raid_joins(server_id,person,seen) VALUES ($1,$2,$3) ON CONFLICT DO NOTHING",
    )
    .bind(id)
    .bind(person.as_str())
    .bind(now)
    .execute(&mut *tx)
    .await?;
    let arrivals =
        sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM raid_joins WHERE server_id=$1")
            .bind(id)
            .fetch_one(&mut *tx)
            .await?;
    if arrivals >= limit {
        sqlx::query("UPDATE raid_policy SET until_time=$2,revision=revision+1 WHERE server_id=$1")
            .bind(id)
            .bind(now + 300)
            .execute(&mut *tx)
            .await?;
        sqlx::query("INSERT INTO guard_log(server_id,event_id,actor,operation,target,reason,outcome,created_at)
            VALUES($1,$2,'Quesadilla','anti-raid',$3,'','ok',$4)")
            .bind(id).bind(format!("raid-{now}")).bind(arrivals.to_string()).bind(now).execute(&mut *tx).await?;
        sqlx::query("DELETE FROM raid_joins WHERE server_id=$1")
            .bind(id)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    if arrivals >= limit {
        logs.send_count(server, Event::Raid, "anti-raid.pause", arrivals, limit);
    }
    Ok(arrivals >= limit)
}

pub(crate) fn paused() -> Reply {
    ui::note(
        "Anti-raid",
        tr(
            "New requests and role grants are paused. Try again in 5 minutes.",
            "Nuove richieste e assegnazioni sospese. Riprova tra 5 minuti.",
        ),
    )
}

fn raid_menu(off: &str) -> Menu {
    let choices = [0, 5, 10, 20]
        .into_iter()
        .map(|n| {
            let label = if n == 0 {
                off.to_string()
            } else {
                format!("{n} / 20 s")
            };
            MenuChoice::new(n.to_string(), label).expect("raid choice")
        })
        .collect();
    Menu::new(
        ui::component("guard:raid"),
        Some("Anti-raid".into()),
        choices,
    )
    .expect("raid menu")
}

fn protection() -> &'static str {
    tr(
        "Distinct joins in 20 s pause greetings, new tickets and role grants for 5 min. No automatic bans.",
        "Ingressi distinti in 20 s sospendono saluti, nuovi ticket e assegnazioni per 5 min. Nessun ban automatico.",
    )
}

impl Guard {
    pub(super) async fn security(
        &self,
        ctx: &Context,
        scope: &Scope,
        g: &Graph,
        arg: &str,
    ) -> Result<Reply> {
        let id = scope.server.as_str();
        let (threshold, until, revision) = sqlx::query_as::<_, (i64, i64, i64)>(
            "SELECT threshold,until_time,revision FROM raid_policy WHERE server_id=$1",
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await?
        .unwrap_or_default();
        let owner = self.owner(ctx, scope);
        let can = |p| g.allows(&self.settings, ctx.ids(), p);
        let manage = owner || can(Power::Raid);
        // Temporary fallback for in-flight button cards published before native menus.
        let selected = if arg == "raid" && ctx.kind() == Some(InteractionKind::Menu) {
            ctx.values().first().map(String::as_str)
        } else {
            arg.strip_prefix("raid:")
        };
        if let Some(value) = selected {
            let Ok(n @ (0 | 5 | 10 | 20)) = value.parse::<i64>() else {
                return Ok(session::stale());
            };
            if !manage {
                return Ok(session::denied());
            }
            let reply = ui::note("Anti-raid", &format!("{threshold} → {n}\n{}", protection()));
            return Ok(self
                .review(ctx, scope, Review::Raid(revision, n), reply)
                .await);
        }
        let phase =
            sqlx::query_scalar::<_, String>("SELECT phase FROM guard_locks WHERE server_id=$1")
                .bind(id)
                .fetch_optional(&self.pool)
                .await?;
        let off = tr("Off", "Disattivato");
        let raid = if until > session::now() {
            format!("{} s", until - session::now())
        } else if threshold == 0 {
            off.into()
        } else {
            format!("{threshold} / 20 s")
        };
        let lock = match phase.as_deref() {
            None => off,
            Some("locked") => tr("On", "Attivo"),
            _ => tr("Check in Matador", "Verifica su Matador"),
        };
        let mut card = Card::new()
            .title(tr("Security", "Sicurezza"))
            .text(protection())
            .field("Anti-raid", raid)
            .field("Lockdown", lock);
        let actions = [
            Power::Kick,
            Power::Ban,
            Power::Unban,
            Power::Add,
            Power::Remove,
        ]
        .into_iter()
        .filter(|&p| can(p))
        .map(Power::key)
        .collect::<Vec<_>>();
        if !actions.is_empty() {
            card = card.field("/mass", actions.join(" · "));
        }
        let mut reply = ui::private(
            ui::illustrated(card, self.settings.guard_art.as_deref())
                .expect("validated guard picture"),
        );
        if manage {
            reply = reply.with_menu(raid_menu(off));
        }
        if owner || can(Power::Log) {
            reply = reply.with_button(ui::button(
                "guard:log:0",
                tr("Security log", "Registro sicurezza"),
            ))
        }
        if owner {
            reply = reply.with_button(ui::button(
                "guard:routes:0",
                tr("Log channels", "Canali di log"),
            ));
            reply = reply.with_button(ui::button("access", tr("Role → action", "Ruolo → azione")))
        }
        if can(Power::Lock) {
            reply = reply.with_button(ui::button("guard:lock", "Lockdown"))
        }
        Ok(self.settings.navigation.private_page(ctx, reply))
    }

    pub(super) async fn save_raid(
        &self,
        ctx: &Context,
        scope: &Scope,
        rev: i64,
        n: i64,
    ) -> Result<Reply> {
        if !self.owner(ctx, scope)
            && !Graph::load(&self.pool, &scope.server).await?.allows(
                &self.settings,
                ctx.ids(),
                Power::Raid,
            )
        {
            return Ok(session::denied());
        }
        let mut tx = self.pool.begin().await?;
        let row=sqlx::query("INSERT INTO raid_policy(server_id,threshold,revision) VALUES($1,$2,1)
            ON CONFLICT(server_id) DO UPDATE SET threshold=$2,until_time=CASE WHEN $2=0 THEN 0 ELSE raid_policy.until_time END,
            revision=raid_policy.revision+1 WHERE raid_policy.revision=$3")
            .bind(scope.server.as_str()).bind(n).bind(rev).execute(&mut *tx).await?;
        if row.rows_affected() != 1 {
            return Ok(session::stale());
        }
        sqlx::query("DELETE FROM raid_joins WHERE server_id=$1")
            .bind(scope.server.as_str())
            .execute(&mut *tx)
            .await?;
        audit::record(&mut tx, scope, ctx, "raid.threshold", &n.to_string(), "").await?;
        tx.commit().await?;
        self.settings
            .logbook
            .staff(scope, Event::Raid, None, "raid.threshold");
        Ok(confirmed())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn distinct_members_trigger_a_temporary_hold_only_in_their_server() {
        let pool = crate::app::greetings::store::Store::open("sqlite::memory:")
            .await
            .unwrap()
            .pool();
        sqlx::query("INSERT INTO raid_policy(server_id,threshold,revision) VALUES('10',5,1)")
            .execute(&pool)
            .await
            .unwrap();
        let join = |s: &str, p: &str, t: i64| {
            let server = ServerId::parse(s).unwrap();
            let actor = MatadorId::parse(p).unwrap();
            let pool = pool.clone();
            async move {
                observe(&pool, &server, &actor, t, &Default::default())
                    .await
                    .unwrap()
            }
        };
        for (p, t) in [
            ("1", 80),
            ("2", 100),
            ("2", 100),
            ("3", 100),
            ("4", 101),
            ("5", 102),
        ] {
            assert!(!join("10", p, t).await);
        }
        assert!(!join("11", "6", 102).await);
        assert!(join("10", "6", 102).await);
        assert!(join("10", "7", 401).await);
        assert!(!join("10", "8", 402).await);
    }
}
