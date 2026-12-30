use std::sync::Arc;
use std::time::Duration;

use sqlx::AnyPool;
use tokio::sync::Mutex;
use tokio::time::{Instant, timeout};
use torero::commands::{CommandOption, CommandOptionKind, PermissionMask};
use torero::components::Card;
use torero::ids::MatadorId;
use torero::{Client, Command, Context, Reply, Result, Router};

use super::language::tr;
use super::logbook::Event;
use super::session::{self, Pending, Scope};
use super::ui;
use crate::config::ServerSettings;

#[derive(Clone, Copy, PartialEq)]
enum Operation {
    Kick,
    Ban,
    Unban,
}

impl Operation {
    fn parse(name: &str) -> Option<Self> {
        match name {
            "kick" => Some(Self::Kick),
            "ban" => Some(Self::Ban),
            "unban" => Some(Self::Unban),
            _ => None,
        }
    }
    fn name(self) -> &'static str {
        match self {
            Self::Kick => "kick",
            Self::Ban => "ban",
            Self::Unban => "unban",
        }
    }
    fn label(self) -> &'static str {
        match self {
            Self::Kick => tr("Kick", "Espelli"),
            Self::Ban => tr("Ban", "Banna"),
            Self::Unban => tr("Unban", "Revoca ban"),
        }
    }
    fn effect(self) -> &'static str {
        match self {
            Self::Kick => tr(
                "They can return with an invitation.",
                "Potrà rientrare con un invito.",
            ),
            Self::Ban => tr(
                "They cannot rejoin until unbanned.",
                "Non potrà rientrare finché il ban resta attivo.",
            ),
            Self::Unban => tr(
                "They can join again. No invitation will be sent.",
                "Potrà rientrare. Non invierò un invito.",
            ),
        }
    }
    fn permission(self) -> PermissionMask {
        if self == Self::Kick {
            PermissionMask::KICK_MEMBERS
        } else {
            PermissionMask::BAN_MEMBERS
        }
    }
}

pub(super) fn commands() -> [Command; 3] {
    [Operation::Kick, Operation::Ban, Operation::Unban].map(|op| {
        let target = if op == Operation::Unban {
            CommandOption::text("member").about("Banned person ID")
        } else {
            CommandOption::new("member", CommandOptionKind::Person).about("Current server member")
        };
        Command::chat(
            op.name(),
            match op {
                Operation::Kick => "Review a member removal as server owner",
                Operation::Ban => "Review a server ban as server owner",
                Operation::Unban => "Review a ban removal by person ID as server owner",
            },
        )
        .needs(op.permission())
        .with_option(target.required())
        .with_option(
            CommandOption::text("reason")
                .about("Private log reason, up to 300 characters")
                .required(),
        )
    })
}

struct Review {
    op: Operation,
    target: MatadorId,
    label: String,
    reason: String,
    expires: Instant,
}

struct Service {
    settings: Arc<ServerSettings>,
    client: Client,
    pool: AnyPool,
    pending: Pending<Review>,
    writing: Mutex<()>,
}

pub(super) fn register(
    router: &mut Router,
    settings: Arc<ServerSettings>,
    pool: AnyPool,
    client: Client,
) -> Result<()> {
    let languages = settings.languages.clone();
    let service = Arc::new(Service {
        settings,
        client,
        pool,
        pending: Pending::new(),
        writing: Mutex::new(()),
    });
    let handler = languages.wrap(move |ctx: Context| {
        let service = service.clone();
        async move {
            Ok(
                match timeout(Duration::from_millis(2800), service.handle(&ctx)).await {
                    Ok(Ok(reply)) => reply,
                    _ => session::uncertain(),
                },
            )
        }
    });
    for cmd in commands() {
        router.command(cmd, handler.clone())?;
    }
    router.button("enforce", handler)?;
    Ok(())
}

impl Service {
    fn target(
        &self,
        ctx: &Context,
        scope: &Scope,
        op: Operation,
        id: &MatadorId,
    ) -> Option<String> {
        let directory = &self.settings.admins.directory;
        let server = directory.server(&scope.server)?;
        let grant = ctx.ids().permissions?;
        if !scope.admin
            || server.owner_id() != Some(&scope.person)
            || !(grant.contains(op.permission()) || grant.contains(PermissionMask::ADMINISTRATOR))
            || !server.text_channels().contains_key(&scope.channel)
            || id == &scope.person
            || id == &directory.bot_id()?
            || id.as_str().starts_with('0')
        {
            return None;
        }
        if op == Operation::Unban {
            if server.username(id).is_some() || server.members().is_some_and(|m| m.contains_key(id))
            {
                return None;
            }
            return Some(format!("ID {id}"));
        }
        Some(format!("{} · {id}", session::display(server.username(id)?)))
    }

    async fn handle(&self, ctx: &Context) -> sqlx::Result<Reply> {
        let Some(scope) = Scope::current(ctx, &self.settings).filter(|s| s.admin) else {
            return Ok(session::denied());
        };
        if ctx.is_command() {
            let Some(op) = ctx.name().and_then(Operation::parse) else {
                return Ok(session::denied());
            };
            let (Ok(Some(target)), Some(reason)) = (
                ctx.matador_id_option("member"),
                session::input(ctx, "reason", 300),
            ) else {
                return Ok(ui::note(
                    tr("Check the request", "Controlla la richiesta"),
                    tr(
                        "Choose a person and give a reason (1–300 characters).",
                        "Indica il membro e il motivo (da 1 a 300 caratteri).",
                    ),
                ));
            };
            let Some(label) = self.target(ctx, &scope, op, &target) else {
                return Ok(ui::note(
                    tr("Cannot verify access", "Verifica non riuscita"),
                    tr(
                        "Only the configured server owner can confirm. Check the member ID and your current permissions.",
                        "Può confermare solo il proprietario configurato. Controlla l'ID e i permessi sul server.",
                    ),
                ));
            };
            let card = Card::new()
                .title(op.label())
                .text(op.effect())
                .field(tr("Person", "Destinatario"), &label)
                .field(tr("Server ID", "ID server"), scope.server.as_str())
                .field(
                    tr("Private reason", "Motivo riservato"),
                    session::display(reason),
                )
                .footer(tr(
                    "Confirm within 30 seconds.",
                    "Conferma entro 30 secondi.",
                ));
            let review = Review {
                op,
                target,
                label,
                reason: reason.into(),
                expires: Instant::now() + Duration::from_secs(30),
            };
            if !self.pending.offer(&scope, ctx, review).await {
                return Ok(session::stale());
            }
            let id = ctx.interaction_id();
            return Ok(ui::private(card)
                .with_button(ui::button(
                    &format!("enforce:cancel:{id}"),
                    tr("Cancel", "Annulla"),
                ))
                .with_button(ui::button(&format!("enforce:apply:{id}"), op.label())));
        }
        let Some((action, id)) = ctx.component_argument().and_then(|s| s.split_once(':')) else {
            return Ok(session::stale());
        };
        if action == "log" {
            let Ok(page) = id.parse::<u32>() else {
                return Ok(session::stale());
            };
            return self.log(&scope, page).await;
        }
        let Some(review) = self.pending.take(&scope, id).await else {
            return Ok(session::stale());
        };
        if action == "cancel" {
            return Ok(ui::note(
                tr("Cancelled", "Annullato"),
                tr("No action taken.", "Nessun provvedimento."),
            )
            .update());
        }
        let Ok(_guard) = self.writing.try_lock() else {
            return Ok(session::stale());
        };
        let valid = || {
            review.expires > Instant::now()
                && self.target(ctx, &scope, review.op, &review.target).as_ref()
                    == Some(&review.label)
        };
        if action != "apply" || !valid() {
            return Ok(session::denied());
        }
        // A timeout after submission leaves an unconfirmed record. Never replay it.
        let inserted=sqlx::query("INSERT INTO moderation_actions(server_id,action_id,actor,target,operation,reason,created_at)
            VALUES ($1,$2,$3,$4,$5,$6,$7) ON CONFLICT DO NOTHING")
            .bind(scope.server.as_str()).bind(id).bind(scope.person.as_str()).bind(review.target.as_str())
            .bind(review.op.name()).bind(&review.reason).bind(session::now()).execute(&self.pool).await?;
        if inserted.rows_affected() != 1 || !valid() {
            return Ok(session::stale());
        }
        let server = self.client.server(&scope.server);
        let member = server.member(review.target.clone());
        let result = match review.op {
            Operation::Kick => member.kick().await,
            Operation::Ban => member.ban().await,
            Operation::Unban => member.unban().await,
        };
        if result.is_err() {
            return Ok(session::uncertain());
        }
        sqlx::query(
            "UPDATE moderation_actions SET confirmed=1 WHERE server_id=$1 AND action_id=$2",
        )
        .bind(scope.server.as_str())
        .bind(id)
        .execute(&self.pool)
        .await?;
        let kind = match review.op {
            Operation::Kick => Event::Kick,
            Operation::Ban => Event::Ban,
            Operation::Unban => Event::Unban,
        };
        self.settings
            .logbook
            .staff(&scope, kind, Some(&review.target), review.op.name());
        Ok(ui::note(
            tr("Confirmed by Matador", "Conferma ricevuta da Matador"),
            &format!("{} · {}", review.op.label(), review.label),
        )
        .with_button(ui::button(
            "enforce:log:0",
            tr("Action log", "Registro provvedimenti"),
        ))
        .update())
    }

    async fn log(&self, scope: &Scope, page: u32) -> sqlx::Result<Reply> {
        let rows = sqlx::query_as::<_, (String, String, String, String, i64, i64)>(
            "SELECT operation,target,actor,reason,confirmed,created_at FROM moderation_actions
            WHERE server_id=$1 ORDER BY created_at DESC,action_id DESC LIMIT 6 OFFSET $2",
        )
        .bind(scope.server.as_str())
        .bind(i64::from(page) * 5)
        .fetch_all(&self.pool)
        .await?;
        let mut reply = ui::note(
            tr("Action log", "Registro provvedimenti"),
            if rows.is_empty() {
                tr("No actions recorded.", "Nessun provvedimento registrato.")
            } else {
                tr(
                    "Check unconfirmed actions in Matador before retrying.",
                    "Prima di riprovare, verifica su Matador gli esiti non confermati.",
                )
            },
        );
        for (action, target, actor, reason, confirmed, time) in rows.iter().take(5) {
            let state = if *confirmed == 1 {
                tr("Confirmed", "Confermato")
            } else {
                tr("Unconfirmed", "Non confermato")
            };
            reply = reply.with_card(
                Card::new()
                    .title(format!("/{action} · {target}"))
                    .text(session::display(reason))
                    .footer(format!("{state} · Staff {actor} · {}", session::age(*time))),
            );
        }
        if page > 0 {
            reply = reply.with_button(ui::button(
                &format!("enforce:log:{}", page - 1),
                tr("Newer", "Più recenti"),
            ));
        }
        if rows.len() > 5 {
            reply = reply.with_button(ui::button(
                &format!("enforce:log:{}", page + 1),
                tr("Older", "Precedenti"),
            ));
        }
        Ok(reply.with_button(ui::button("moderate", tr("Moderation", "Moderazione"))))
    }
}
