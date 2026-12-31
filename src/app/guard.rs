mod access;
mod audit;
mod lockdown;
mod logging;
mod mass;
pub(crate) mod picker;
mod raid;
mod verify;

use std::sync::Arc;
use std::time::Duration;

use sqlx::{AnyPool, Result};
use tokio::time::timeout;
use torero::commands::{CommandOption, CommandOptionKind};
use torero::events::{InteractionContextIds, InteractionKind, ServerSnapshot};
use torero::ids::{MatadorId, ServerId};
use torero::{Client, Command, Context, Reply, Router};

use self::access::{Graph, Power};
use super::language::tr;
use super::logbook::Event;
use super::session::{self, Pending, Scope};
use super::ui;
use crate::config::ServerSettings;

pub(super) use raid::{frozen, on_join, paused};
pub(super) use verify::reserved;

pub(super) async fn protected_role(
    pool: &AnyPool,
    server: &ServerId,
    role: &MatadorId,
) -> Result<bool> {
    Ok(Graph::load(pool, server).await?.protected(role))
}

pub(super) fn commands() -> [Command; 5] {
    let role = || CommandOption::new("role", CommandOptionKind::Role).about("Server role");
    [
        Command::chat("guard", "Check raid protection, lockdown and the staff log"),
        Command::chat(
            "access",
            "View the permission graph or edit a staff role as owner",
        )
        .with_option(role()),
        Command::chat(
            "mass",
            "Review a staff operation on up to 10 explicit member IDs",
        )
        .with_option(
            CommandOption::text("action")
                .choices(["add", "remove", "kick", "ban", "unban"])
                .required(),
        )
        .with_option(
            CommandOption::text("members")
                .about("Comma-separated IDs")
                .required(),
        )
        .with_option(
            CommandOption::text("reason")
                .about("Staff log reason")
                .required(),
        )
        .with_option(role()),
        Command::chat(
            "lockdown",
            "Review locking or restoring the default server role",
        ),
        Command::chat(
            "verify",
            "Verify yourself or select a dedicated role as owner",
        )
        .with_option(role()),
    ]
}

struct Guard {
    settings: Arc<ServerSettings>,
    pool: AnyPool,
    client: Client,
    pending: Pending<Review>,
    routes: Pending<logging::Route>,
    challenges: verify::Challenges,
}

enum Review {
    Edit(access::Edit),
    Mass(mass::Batch),
    Lock(lockdown::Change),
    Raid(i64, i64),
    Verify(verify::Change),
    VerifyPage(verify::Page),
}

pub(super) fn register(
    router: &mut Router,
    settings: Arc<ServerSettings>,
    pool: AnyPool,
    client: Client,
) -> torero::Result<()> {
    let lang = settings.languages.clone();
    let guard = Arc::new(Guard {
        settings,
        pool,
        client,
        pending: Pending::new(),
        routes: Pending::new(),
        challenges: verify::Challenges::default(),
    });
    let handler = lang.wrap(move |ctx: Context| {
        let guard = guard.clone();
        async move {
            Ok(
                match timeout(Duration::from_millis(3200), guard.route(&ctx)).await {
                    Ok(Ok(reply)) => reply,
                    _ => session::uncertain(),
                },
            )
        }
    });
    for cmd in commands() {
        router.command(cmd, handler.clone())?;
    }
    for route in ["guard", "verify", "access"] {
        router.button(route, handler.clone())?;
    }
    router.menu("access", handler.clone())?;
    router.menu("guard", handler.clone())?;
    router.menu("verify", handler.clone())?;
    router.form("verify", handler)?;
    Ok(())
}

pub(super) async fn can_setup(
    pool: &AnyPool,
    settings: &ServerSettings,
    ids: &InteractionContextIds,
) -> bool {
    let Some(server) = ids.server_id.as_ref().filter(|s| settings.admins.serves(s)) else {
        return false;
    };
    if ids.permissions.is_none() {
        return false;
    }
    Graph::load(pool, server)
        .await
        .is_ok_and(|g| g.allows(settings, ids, Power::Setup))
}

impl Guard {
    fn snapshot(&self, scope: &Scope) -> Option<Arc<ServerSnapshot>> {
        self.settings
            .admins
            .directory
            .server(&scope.server)
            .filter(|s| s.text_channels().contains_key(&scope.channel))
    }

    fn owner(&self, ctx: &Context, scope: &Scope) -> bool {
        scope.admin
            && self
                .snapshot(scope)
                .is_some_and(|s| s.owner_id() == Some(&scope.person))
            && ctx
                .ids()
                .permissions
                .is_some_and(|p| p.contains(torero::commands::PermissionMask::ADMINISTRATOR))
    }

    async fn review(&self, ctx: &Context, scope: &Scope, review: Review, reply: Reply) -> Reply {
        if !self.pending.offer(scope, ctx, review).await {
            return session::stale();
        }
        let id = ctx.interaction_id();
        reply
            .with_button(ui::button(
                &format!("guard:cancel:{id}"),
                tr("Cancel", "Annulla"),
            ))
            .with_button(ui::primary(
                &format!("guard:apply:{id}"),
                tr("Confirm", "Conferma"),
            ))
    }

    async fn route(&self, ctx: &Context) -> Result<Reply> {
        let Some(scope) = Scope::current(ctx, &self.settings) else {
            return Ok(session::denied());
        };
        let name = ctx
            .name()
            .unwrap_or_default()
            .split(':')
            .next()
            .unwrap_or_default();
        let arg = ctx.component_argument().unwrap_or("");
        if name == "verify" {
            return self.verification(ctx, &scope, arg).await;
        }
        if name == "access" {
            let reply = self.access(ctx, &scope, arg).await?;
            return Ok(self.settings.navigation.private_page(ctx, reply));
        }
        if name == "guard" && arg.starts_with("routes:") {
            return self.logging(ctx, &scope, &arg[7..]).await;
        }
        if name == "guard"
            && ctx.kind() == Some(InteractionKind::Button)
            && let Some((verb @ ("apply" | "cancel"), nonce)) = arg.split_once(':')
        {
            let Some(review) = self.pending.take(&scope, nonce).await else {
                return Ok(session::stale());
            };
            if verb == "cancel" {
                return Ok(ui::note(
                    tr("Cancelled", "Annullato"),
                    tr("No changes.", "Nessuna modifica."),
                )
                .with_button(ui::button("guard", tr("Security", "Sicurezza")))
                .update());
            }
            return match review {
                Review::Edit(edit) => self.save_access(ctx, &scope, edit).await,
                Review::Mass(batch) => self.apply_mass(ctx, &scope, batch).await,
                Review::Lock(change) => self.apply_lock(ctx, &scope, change).await,
                Review::Raid(revision, n) => self.save_raid(ctx, &scope, revision, n).await,
                Review::Verify(change) => self.save_verification(ctx, &scope, change).await,
                Review::VerifyPage(_) => Ok(session::stale()),
            };
        }
        let graph = Graph::load(&self.pool, &scope.server).await?;
        match name {
            "mass" if ctx.is_command() => self.mass(ctx, &scope, &graph).await,
            "lockdown" => Ok(self
                .settings
                .navigation
                .private_page(ctx, self.lockdown(ctx, &scope, &graph).await?)),
            "guard" if arg == "lock" => Ok(self
                .settings
                .navigation
                .private_page(ctx, self.lockdown(ctx, &scope, &graph).await?)),
            "guard"
                if arg.starts_with("log:")
                    && (self.owner(ctx, &scope)
                        || graph.allows(&self.settings, ctx.ids(), Power::Log)) =>
            {
                Ok(self
                    .settings
                    .navigation
                    .private_page(ctx, self.log(&scope, arg).await?))
            }
            "guard" if self.owner(ctx, &scope) || graph.any(&self.settings, ctx.ids()) => {
                self.security(ctx, &scope, &graph, arg).await
            }
            _ => Ok(session::denied()),
        }
    }
}

fn role_name(server: &ServerSnapshot, id: &MatadorId) -> String {
    let name = server.role_name(id).unwrap_or("?");
    format!(
        "{} · {id}",
        session::display(name).chars().take(35).collect::<String>()
    )
}

fn confirmed() -> Reply {
    ui::note(tr("Saved", "Salvato"), tr("Security", "Sicurezza"))
        .with_button(ui::button("guard", tr("Security", "Sicurezza")))
        .update()
}
