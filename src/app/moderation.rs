use std::sync::Arc;
use std::time::Duration;

use sqlx::AnyPool;
use tokio::time::timeout;
use torero::commands::{CommandOption, CommandOptionKind};
use torero::components::{Card, Form, FormField};
use torero::ids::MatadorId;
use torero::{Command, Context, Reply, Result, Router};

use super::language::tr;
use super::logbook::Event;
use super::session::{self, Pending, Scope};
use super::ui;
use crate::config::ServerSettings;

pub(super) fn commands() -> [Command; 3] {
    let member = CommandOption::new("member", CommandOptionKind::Person).about("Server member");
    [
        Command::chat("mod", "Review moderation tools and automatic filters"),
        Command::chat("warn", "Preview a private warning for a server member")
            .with_option(member.clone().required())
            .with_option(
                CommandOption::text("reason")
                    .about("Reason, up to 400 characters")
                    .required(),
            ),
        Command::chat(
            "warnings",
            "Read your warnings, or review a member's record as staff",
        )
        .with_option(member),
    ]
}

enum Action {
    Form,
    Issue(MatadorId, String),
    Revoke(String, MatadorId),
}

struct Moderation {
    pool: AnyPool,
    settings: Arc<ServerSettings>,
    pending: Pending<Action>,
}

pub(super) fn register(
    router: &mut Router,
    settings: Arc<ServerSettings>,
    pool: AnyPool,
) -> Result<()> {
    let languages = settings.languages.clone();
    let service = Arc::new(Moderation {
        pool,
        settings,
        pending: Pending::new(),
    });
    let handler = languages.wrap(move |ctx: Context| {
        let service = service.clone();
        async move {
            Ok(
                match timeout(Duration::from_secs(3), service.handle(&ctx)).await {
                    Ok(Ok(reply)) => reply,
                    _ => session::uncertain(),
                },
            )
        }
    });
    for cmd in commands() {
        router.command(cmd, handler.clone())?;
    }
    router.button("moderate", handler.clone())?;
    router.form("warning", handler)?;
    Ok(())
}

impl Moderation {
    fn eligible(&self, scope: &Scope, member: &MatadorId) -> bool {
        scope.person != *member
            && self
                .settings
                .admins
                .directory
                .server(&scope.server)
                .is_some_and(|s| {
                    s.owner_id() != Some(member)
                        && (s.username(member).is_some()
                            || s.members().is_some_and(|m| m.contains_key(member)))
                })
    }

    async fn handle(&self, ctx: &Context) -> sqlx::Result<Reply> {
        let Some(scope) = Scope::current(ctx, &self.settings) else {
            return Ok(session::denied());
        };
        let staff = self.settings.admins.permits(ctx.ids());
        let arg = ctx.component_argument().unwrap_or_default();
        let parts = arg.split(':').collect::<Vec<_>>();
        let op = parts.as_slice();
        if ctx.name() == Some("warnings") || matches!(op, ["list", _, _]) {
            let (member, page) = if let ["list", member, page] = op {
                (MatadorId::parse(member).ok(), page.parse::<u32>().ok())
            } else if ctx.event().options.is_empty() {
                (Some(scope.person.clone()), Some(0))
            } else {
                (ctx.matador_id_option("member").ok().flatten(), Some(0))
            };
            let (Some(member), Some(page)) = (member, page) else {
                return Ok(session::stale());
            };
            if !staff && member != scope.person {
                return Ok(session::denied());
            }
            let reply = self.history(&scope, &member, staff, page).await?;
            return Ok(self.settings.navigation.private_page(ctx, reply));
        }
        if !staff {
            return Ok(session::denied());
        }
        if ctx.name() == Some("warn") || ctx.name().is_some_and(|s| s.starts_with("warning:")) {
            if !ctx.is_command()
                && !matches!(self.pending.take(&scope, arg).await, Some(Action::Form))
            {
                return Ok(session::stale());
            }
            let (Ok(Some(member)), Some(reason)) = (
                ctx.matador_id_option("member"),
                session::input(ctx, "reason", 400),
            ) else {
                return Ok(ui::note(
                    tr("Check the warning", "Controlla l'avviso"),
                    tr(
                        "Choose a member and enter a reason (1–400 characters).",
                        "Scegli un membro e indica il motivo (1–400 caratteri).",
                    ),
                ));
            };
            if !self.eligible(&scope, &member) {
                return Ok(ui::note(
                    tr("Unavailable member", "Destinatario non disponibile"),
                    tr(
                        "Choose a known member other than yourself or the owner.",
                        "Scegli un membro che posso verificare, diverso da te e dal proprietario.",
                    ),
                ));
            }
            let preview=Card::new().title(tr("Confirm warning","Conferma avviso"))
                .text(session::display(reason)).field("ID",member.as_str()).footer(tr(
                    "Visible to this member and staff in /warnings. No DM or automatic penalty.",
                    "Visibile al membro e allo staff in /warnings. Nessun messaggio diretto o sanzione automatica."
                ));
            return Ok(self
                .confirm(ctx, &scope, Action::Issue(member, reason.into()), preview)
                .await);
        }
        let reply = match op {
            [""] => self
                .settings
                .navigation
                .show(ctx, overview(self.settings.moderation_art.as_deref())),
            ["new"] => {
                if !self.pending.offer(&scope, ctx, Action::Form).await {
                    return Ok(session::stale());
                }
                let fields = vec![
                    FormField::new(ui::component("member"), tr("Member ID", "ID membro"), false)
                        .expect("label"),
                    FormField::new(
                        ui::component("reason"),
                        tr("Reason (1–400)", "Motivo (1–400)"),
                        true,
                    )
                    .expect("label"),
                ];
                let component = ui::component(&format!("warning:{}", ctx.interaction_id()));
                let form = Form::new(component, tr("New warning", "Nuovo avviso"), fields)
                    .expect("warning form");
                Reply::default().with_form(form)
            }
            ["revoke", id] => {
                let row = sqlx::query_as::<_, (String, String)>(
                    "SELECT member_id,reason FROM server_warnings
                     WHERE server_id=$1 AND warning_id=$2 AND revoked_at IS NULL",
                )
                .bind(scope.server.as_str())
                .bind(*id)
                .fetch_optional(&self.pool)
                .await?;
                let Some((member, reason)) = row else {
                    return Ok(session::stale());
                };
                let Ok(member) = MatadorId::parse(&member) else {
                    return Ok(session::stale());
                };
                let card = Card::new()
                    .title(tr("Revoke this warning?", "Revocare questo avviso?"))
                    .field("ID", member.as_str())
                    .text(session::display(&reason));
                self.confirm(ctx, &scope, Action::Revoke(id.to_string(), member), card)
                    .await
            }
            ["apply" | "cancel", id] => {
                let Some(action) = self.pending.take(&scope, id).await else {
                    return Ok(session::stale());
                };
                if op[0] == "cancel" {
                    return Ok(ui::note(
                        tr("Cancelled", "Annullato"),
                        tr("No changes.", "Nessuna modifica."),
                    )
                    .with_button(ui::button("moderate", tr("Moderation", "Moderazione")))
                    .update());
                }
                self.apply(&scope, id, action).await?
            }
            _ => session::stale(),
        };
        Ok(reply)
    }

    async fn apply(&self, scope: &Scope, id: &str, action: Action) -> sqlx::Result<Reply> {
        let server = scope.server.as_str();
        let (result, member, op) = match action {
            Action::Issue(member, reason) if self.eligible(scope, &member) => {
                let result=sqlx::query(
                    "INSERT INTO server_warnings(server_id,warning_id,member_id,moderator_id,reason,created_at)
                     VALUES ($1,$2,$3,$4,$5,$6) ON CONFLICT DO NOTHING"
                )
                    .bind(server).bind(id).bind(member.as_str()).bind(scope.person.as_str())
                    .bind(reason).bind(session::now()).execute(&self.pool).await?;
                (result, member, "warn")
            }
            Action::Revoke(warning, member) => {
                let result = sqlx::query(
                    "UPDATE server_warnings SET revoked_at=$1,revoked_by=$2
                     WHERE server_id=$3 AND warning_id=$4 AND revoked_at IS NULL",
                )
                .bind(session::now())
                .bind(scope.person.as_str())
                .bind(server)
                .bind(warning)
                .execute(&self.pool)
                .await?;
                (result, member, "warn.revoke")
            }
            _ => return Ok(session::stale()),
        };
        if result.rows_affected() != 1 {
            return Ok(session::stale());
        }
        self.settings
            .logbook
            .staff(scope, Event::Warning, Some(&member), op);
        Ok(self.history(scope, &member, true, 0).await?.update())
    }

    async fn confirm(&self, ctx: &Context, scope: &Scope, action: Action, card: Card) -> Reply {
        if !self.pending.offer(scope, ctx, action).await {
            return session::stale();
        }
        let id = ctx.interaction_id();
        ui::private(card)
            .with_button(ui::button(
                &format!("moderate:apply:{id}"),
                tr("Confirm", "Conferma"),
            ))
            .with_button(ui::button(
                &format!("moderate:cancel:{id}"),
                tr("Cancel", "Annulla"),
            ))
    }

    async fn history(
        &self,
        scope: &Scope,
        member: &MatadorId,
        staff: bool,
        page: u32,
    ) -> sqlx::Result<Reply> {
        let rows=sqlx::query_as::<_,(String,String,String,i64,Option<i64>)>(
            "SELECT warning_id,moderator_id,reason,created_at,revoked_at FROM server_warnings
             WHERE server_id=$1 AND member_id=$2 ORDER BY created_at DESC,warning_id DESC LIMIT 5 OFFSET $3")
            .bind(scope.server.as_str()).bind(member.as_str()).bind(i64::from(page)*4).fetch_all(&self.pool).await?;
        let mut reply = ui::scene(
            &format!("{} · {member}", tr("Warnings", "Avvisi")),
            if rows.is_empty() {
                tr("No warnings.", "Nessun avviso.")
            } else {
                tr("Newest first.", "Dal più recente.")
            },
            self.settings.moderation_art.as_deref(),
        );
        for (i, (id, author, reason, created, revoked)) in rows.iter().take(4).enumerate() {
            let state = if revoked.is_some() {
                tr("Revoked", "Revocato")
            } else {
                tr("Active", "Attivo")
            };
            let mut card = Card::new()
                .title(format!("{}. {state} · {}", i + 1, session::age(*created)))
                .text(session::display(reason));
            if staff {
                card = card.footer(format!("{}: {author}", tr("Staff", "Staff")));
                if revoked.is_none() {
                    reply = reply.with_button(ui::button(
                        &format!("moderate:revoke:{id}"),
                        &format!("{} {}", tr("Revoke", "Revoca"), i + 1),
                    ));
                }
            }
            reply = reply.with_card(card);
        }
        if page > 0 {
            reply = reply.with_button(ui::button(
                &format!("moderate:list:{member}:{}", page - 1),
                tr("Newer", "Più recenti"),
            ));
        }
        if rows.len() > 4 {
            reply = reply.with_button(ui::button(
                &format!("moderate:list:{member}:{}", page + 1),
                tr("Older", "Precedenti"),
            ));
        }
        if staff {
            reply = reply.with_button(ui::button("moderate", tr("Moderation", "Moderazione")));
        }
        Ok(reply)
    }
}

fn overview(picture: Option<&str>) -> Reply {
    let text = tr(
        "Issue a warning with /warn. Check a member's history with /warnings member. Manage Matador's built-in filters here.",
        "Usa /warn per registrare un avviso e /warnings member per controllare lo storico. Da qui puoi anche gestire i filtri di Matador.",
    );
    ui::scene(tr("Moderation", "Moderazione"), text, picture)
        .with_card(
            Card::new()
                .title(tr("Server owner", "Proprietario del server"))
                .field("/kick", tr("Remove a member.", "Espelli un membro."))
                .field(
                    "/ban",
                    tr("Block rejoining.", "Impedisci a un membro di rientrare."),
                )
                .field(
                    "/unban",
                    tr("Lift a ban by ID.", "Revoca un ban tramite ID."),
                )
                .footer(tr(
                    "Review the person and reason before confirming.",
                    "Verifica destinatario e motivo prima di confermare.",
                )),
        )
        .with_button(ui::button(
            "enforce:log:0",
            tr("Action log", "Registro provvedimenti"),
        ))
        .with_button(ui::button(
            "moderate:new",
            tr("New warning", "Nuovo avviso"),
        ))
        .with_button(ui::button("filters", "AutoMod"))
        .with_button(ui::button("open-setup", tr("Setup", "Configurazione")))
}
