mod alerts;
mod editor;
mod faq;
mod rooms;
mod store;
mod template;
mod triage;
mod view;

use std::sync::Arc;
use std::time::Duration;

use sqlx::AnyPool;
use tokio::time::timeout;
use torero::events::InteractionKind;
use torero::{Command, Context, Reply, Result, Router};

use self::store::{Ticket, Tickets};
use self::template::{Template, Topic};
use super::session::{self, Pending, Scope};
use crate::config::ServerSettings;
pub(super) use faq::faq_command;

pub(super) fn command() -> Command {
    Command::chat(
        "ticket",
        "Open a private support ticket, read replies or manage the staff queue",
    )
}

struct Desk {
    settings: Arc<ServerSettings>,
    tickets: Tickets,
    pending: Pending<Prompt>,
    alerts: alerts::Alerts,
    client: torero::Client,
    room_jobs: rooms::RoomJobs,
    /// Bounds concurrent transcript exports; tasks are owned, never queued.
    export_permits: std::sync::Arc<tokio::sync::Semaphore>,
}

enum Prompt {
    Article(faq::Edit),
    Answer(String, i64, faq::Article),
    New(Intake),
    Edit(i64, editor::Edit),
    Note(String, i64),
    Reply(String, i64),
    Close(String, i64),
    RoomSetup(rooms::RoomSetup),
    RoomDisable(i64),
    RoomClose(String, i64),
    RoomClosing(String, i64, String),
    RoomArchive(String, i64),
    RoomAbandon(String, i64),
    RoomTool(String, i64, rooms::Tool),
    RoomToolConfirm(String, i64, rooms::Tool, String),
    RoomAnswer(String, i64, String, i64),
    RoomDelete(String, i64),
}

struct Intake {
    slot: usize,
    version: i64,
    topic: Topic,
}

#[derive(Clone, Copy)]
enum Action<'a> {
    Answer(&'a faq::Article),
    Message(&'a str),
    Claim,
    Release,
    Close,
    Reopen,
}

impl Action<'_> {
    fn key(self) -> &'static str {
        match self {
            Self::Message(_) | Self::Answer(_) => "message",
            Self::Claim => "claim",
            Self::Release => "release",
            Self::Close => "close",
            Self::Reopen => "reopen",
        }
    }
}

impl Ticket {
    fn requester(&self, scope: &Scope) -> bool {
        self.requester == scope.person.as_str()
    }

    fn allows(&self, scope: &Scope, staff: bool, action: Action<'_>) -> bool {
        let owner = self.requester(scope);
        let assigned = self.assigned.as_deref() == Some(scope.person.as_str());
        if self.closed {
            return matches!(action, Action::Reopen) && staff && !owner;
        }
        match action {
            Action::Claim => staff && !owner && self.assigned.is_none(),
            Action::Release => {
                staff && !owner && self.assigned.is_some() && (assigned || scope.admin)
            }
            Action::Close => owner || staff && assigned,
            Action::Message(_) => owner || staff && assigned,
            Action::Answer(_) => !owner && staff && assigned,
            Action::Reopen => false,
        }
    }
}

pub(super) fn register(
    router: &mut Router,
    settings: Arc<ServerSettings>,
    pool: AnyPool,
    client: torero::Client,
) -> Result<()> {
    let lang = settings.languages.clone();
    let service = Arc::new(Desk {
        alerts: alerts::Alerts::start(pool.clone(), settings.clone(), client.clone()),
        room_jobs: rooms::RoomJobs::start(pool.clone(), settings.clone(), client.clone()),
        export_permits: std::sync::Arc::new(tokio::sync::Semaphore::new(4)),
        settings,
        tickets: Tickets(pool),
        pending: Pending::new(),
        client,
    });
    rooms::retention::start(Arc::downgrade(&service));
    let handler = lang.wrap(move |ctx: Context| {
        let service = service.clone();
        async move {
            let Some(scope) = Scope::current(&ctx, &service.settings) else {
                return Ok(session::denied());
            };
            if !scope.activated(&service.settings, &service.tickets.0).await {
                return Ok(session::denied());
            }
            let reply = match timeout(Duration::from_secs(3), service.handle(&ctx, &scope)).await {
                Ok(Ok(reply)) => reply,
                _ => session::uncertain(),
            };
            Ok(reply)
        }
    });
    router.command(command(), handler.clone())?;
    router.command(faq_command(), handler.clone())?;
    router.button("desk", handler.clone())?;
    router.menu("desk", handler.clone())?;
    router.form("desk", handler)?;
    Ok(())
}

impl Desk {
    /// Disposable private navigation pages retire the viewer's previous page.
    /// Terminal answers — receipts, notes, forms, challenges, errors and
    /// updates to shared panels — pass through untouched.
    async fn handle(&self, ctx: &Context, scope: &Scope) -> sqlx::Result<Reply> {
        let reply = self.dispatch(ctx, scope).await?;
        if Self::navigation(ctx, &reply) {
            return Ok(self.settings.navigation.private_page(ctx, reply));
        }
        Ok(reply)
    }

    /// Explicit route-based classification, never payload introspection:
    /// only the read-only browsing routes produce disposable pages.
    fn navigation(ctx: &Context, reply: &Reply) -> bool {
        // Terminal denials and stale notices are answers, not navigation
        // pages: they must never replace the page the member still uses.
        if !reply.is_private() || *reply == session::stale() || *reply == session::denied() {
            return false;
        }
        let args = ctx.component_argument().unwrap_or_default();
        let mut parts = args.split(':');
        match parts.next().unwrap_or("") {
            "" | "list" | "settings" | "summary" | "faq" | "answers" | "alerts" | "topics"
            | "view" | "cancel" | "filter" => true,
            // Editor screens are navigation; the confirmed publish is a receipt.
            "edit" => parts.next().unwrap_or("") != "confirm",
            "room" => matches!(
                parts.next().unwrap_or(""),
                "queue"
                    | "manage"
                    | "notes"
                    | "notespage"
                    | "setup"
                    | "begin"
                    | "cat"
                    | "role"
                    | "prefix"
                    | "default"
                    | "destination"
                    | "noarchive"
                    | "mode"
                    | "retention"
            ),
            _ => false,
        }
    }

    async fn dispatch(&self, ctx: &Context, scope: &Scope) -> sqlx::Result<Reply> {
        let admin = scope.admin;
        let template = self.tickets.template(scope).await?;
        let staff = admin || template.agent(scope);
        if ctx.is_command() && ctx.name() == Some("faq") {
            return self.articles(scope, ctx.text_option("search"), None).await;
        }
        let args = ctx
            .component_argument()
            .unwrap_or_default()
            .split(':')
            .collect::<Vec<_>>();
        if ctx.kind() == Some(InteractionKind::Form) {
            let ["submit", id] = args.as_slice() else {
                return Ok(session::stale());
            };
            return self.submit(ctx, scope, staff, id, true).await;
        }
        if let ["room", rest @ ..] = args.as_slice() {
            return self.route_room(ctx, scope, rest).await;
        }
        let args = if ctx.kind() == Some(InteractionKind::Menu) {
            let [value] = ctx.values() else {
                return Ok(session::stale());
            };
            match args.as_slice() {
                ["filter"] if staff => return self.list(scope, staff, value, false, 0).await,
                ["faq"] => return self.article(scope, value).await,
                ["answers", id, rev] if staff => {
                    return self.answer(ctx, scope, id, rev, value).await;
                }
                ["open", server, rev] => vec!["open", *server, *rev, value.as_str()],
                _ => return Ok(session::denied()),
            }
        } else {
            args
        };
        match args.as_slice() {
            [""] => self.home(scope, staff).await,
            ["list", mode, status @ ("open" | "closed"), page] => {
                let Ok(page) = page.parse::<u32>() else {
                    return Ok(session::stale());
                };
                self.list(scope, staff, mode, *status == "closed", page)
                    .await
            }
            ["settings"] if admin => self.settings_view(scope).await,
            ["summary"] if staff => self.summary(scope).await,
            ["faq"] => self.articles(scope, None, None).await,
            ["faq", rest @ ..] if admin => self.manage_article(ctx, scope, rest).await,
            ["answers", id, rev] if staff => self.articles(scope, None, Some((id, rev))).await,
            ["alerts", args @ ..] => self.alerts_view(scope, args).await,
            ["edit", args @ ..] if admin => self.editor(ctx, scope, template, args).await,
            ["edit", ..] => Ok(session::denied()),
            ["intake", rev] if admin => {
                let Ok(rev) = rev.parse::<i64>() else {
                    return Ok(session::stale());
                };
                if !self.tickets.intake(scope, rev).await? {
                    return Ok(session::stale());
                }
                self.settings_view(scope).await
            }
            ["new"] => self.open(ctx, scope, &template, 0).await,
            ["topics"] => Ok(self.panel(scope, &template).private()),
            ["open", server, rev, i] if *server == scope.server.as_str() => {
                let Ok(i) = i.parse::<usize>() else {
                    return Ok(session::stale());
                };
                if rev.parse::<i64>().ok() != Some(template.panel_version) {
                    return Ok(self.panel(scope, &template).private());
                }
                self.open(ctx, scope, &template, i).await
            }
            ["work", args @ ..] => self.triage(ctx, scope, staff, args).await,
            ["confirm", nonce] => self.submit(ctx, scope, staff, nonce, false).await,
            ["cancel", nonce] => match self.pending.take(scope, nonce).await {
                Some(Prompt::Close(id, _) | Prompt::Answer(id, _, _)) => {
                    self.read(scope, staff, &id, 0).await
                }
                Some(Prompt::Article(_)) => self.articles(scope, None, None).await,
                Some(Prompt::RoomSetup(_) | Prompt::RoomDisable(_)) => {
                    let template = self.tickets.template(scope).await?;
                    self.room_setup(ctx, scope, &template, &["setup"]).await
                }
                Some(
                    Prompt::RoomClose(id, _)
                    | Prompt::RoomClosing(id, _, _)
                    | Prompt::RoomArchive(id, _)
                    | Prompt::RoomAbandon(id, _)
                    | Prompt::RoomTool(id, _, _)
                    | Prompt::RoomToolConfirm(id, _, _, _)
                    | Prompt::RoomAnswer(id, _, _, _)
                    | Prompt::RoomDelete(id, _),
                ) => self.room_cancel(scope, &id).await,
                _ => Ok(session::stale()),
            },
            ["view", id, page] => {
                let Ok(page) = page.parse::<u32>() else {
                    return Ok(session::stale());
                };
                self.read(scope, staff, id, page).await
            }
            [op, id, revision] => {
                let Some(ticket) = self.tickets.find(scope, id, staff).await? else {
                    return Ok(session::denied());
                };
                if revision.parse::<i64>().ok() != Some(ticket.revision) {
                    return Ok(view::refresh(id));
                }
                let action = match *op {
                    "claim" => Action::Claim,
                    "release" => Action::Release,
                    "close" => Action::Close,
                    "reopen" => Action::Reopen,
                    "reply" => Action::Message(""),
                    _ => return Ok(session::denied()),
                };
                if !ticket.allows(scope, staff, action) {
                    return Ok(session::denied());
                }
                let prompt = match action {
                    Action::Close => Prompt::Close(ticket.id, ticket.revision),
                    Action::Message(_) => Prompt::Reply(ticket.id, ticket.revision),
                    _ => return self.change(scope, staff, &ticket, action).await,
                };
                if !self.pending.offer(scope, ctx, prompt).await {
                    return Ok(session::stale());
                }
                Ok(if matches!(action, Action::Close) {
                    view::confirm(ctx, &ticket.subject)
                } else {
                    view::form(ctx, None)
                })
            }
            _ => Ok(session::denied()),
        }
    }

    async fn open(
        &self,
        ctx: &Context,
        scope: &Scope,
        template: &Template,
        slot: usize,
    ) -> sqlx::Result<Reply> {
        let Some(topic) = template.topic(slot) else {
            return Ok(session::stale());
        };
        if !self.tickets.policy(scope).await?.0 {
            return Ok(view::paused());
        }
        if template.rooms.is_some()
            && let Some(room) = rooms::Rooms(self.tickets.0.clone()).active(scope).await?
        {
            return Ok(rooms::panel::active_notice(&self.settings, &room));
        }
        if let Some(open) = self
            .tickets
            .list(scope, "mine", false, 0)
            .await?
            .iter()
            .find(|t| t.category == slot as i64)
        {
            return self
                .read(scope, scope.admin || template.agent(scope), &open.id, 0)
                .await;
        }
        let form = view::form(ctx, Some(&topic));
        let intake = Intake {
            slot,
            version: template.revision,
            topic,
        };
        if !self.pending.offer(scope, ctx, Prompt::New(intake)).await {
            return Ok(session::stale());
        }
        Ok(form)
    }

    async fn submit(
        &self,
        ctx: &Context,
        scope: &Scope,
        staff: bool,
        nonce: &str,
        form: bool,
    ) -> sqlx::Result<Reply> {
        let Some(prompt) = self.pending.take(scope, nonce).await else {
            return Ok(session::stale());
        };
        let body = session::input(ctx, "body", 800);
        let (id, revision, action) = match prompt {
            Prompt::Article(edit) if scope.admin => {
                return self.submit_article(ctx, scope, edit, form).await;
            }
            Prompt::Answer(id, rev, ref article) if staff && !form => {
                (id, rev, Action::Answer(article))
            }
            Prompt::Edit(version, action) if form => {
                return self.save_edit(ctx, scope, version, action).await;
            }
            Prompt::Note(id, rev) if form && staff => {
                return self.save_note(ctx, scope, &id, rev).await;
            }
            Prompt::New(intake) if form => {
                if super::guard::frozen(&self.tickets.0, &scope.server).await? {
                    return Ok(super::guard::paused());
                }
                let (Some(subject), Some(body)) = (
                    session::input(ctx, "subject", 64).filter(|s| !s.contains('\n')),
                    body,
                ) else {
                    return Ok(view::invalid());
                };
                {
                    let template = self.tickets.template(scope).await?;
                    if template.rooms.is_some() {
                        return self.create_room(scope, &intake, nonce, subject, body).await;
                    }
                }
                if !self
                    .tickets
                    .create(scope, nonce, subject, body, &intake)
                    .await?
                {
                    return Ok(view::conflict());
                }
                self.alerts.notify(scope, None);
                return self.read(scope, staff, nonce, 0).await;
            }
            Prompt::Reply(id, rev) if form => {
                let Some(body) = body else {
                    return Ok(view::invalid());
                };
                (id, rev, Action::Message(body))
            }
            Prompt::Close(id, rev) if !form => (id, rev, Action::Close),
            Prompt::RoomSetup(setup) if form => {
                return self.room_prefix_input(ctx, scope, setup).await;
            }
            Prompt::RoomSetup(setup) if !form => {
                return self
                    .save_room_setup(scope, setup, ctx.interaction_id().clone())
                    .await;
            }
            Prompt::RoomDisable(revision) if !form => {
                return self.disable_rooms(scope, revision).await;
            }
            Prompt::RoomClose(id, rev) if form => {
                return self.room_close_reason(ctx, scope, &id, rev).await;
            }
            Prompt::RoomClosing(id, rev, reason) if !form => {
                return self
                    .room_confirmed(scope, &id, rev, "close", "closed", Some(&reason))
                    .await;
            }
            Prompt::RoomArchive(id, rev) if !form => {
                return self
                    .room_confirmed(scope, &id, rev, "archive", "archived", None)
                    .await;
            }
            Prompt::RoomAbandon(id, rev) if !form => {
                return self.room_abandoned(scope, &id, rev).await;
            }
            Prompt::RoomTool(id, rev, tool) if form => {
                return self.room_tool_input(ctx, scope, &id, rev, tool).await;
            }
            Prompt::RoomToolConfirm(id, rev, tool, person) if !form => {
                return self
                    .room_tool_confirmed(scope, &id, rev, tool, &person)
                    .await;
            }
            Prompt::RoomAnswer(id, rev, article, article_rev) if !form => {
                return self
                    .room_answer_post(scope, &id, rev, &article, article_rev)
                    .await;
            }
            Prompt::RoomDelete(id, rev) if !form => {
                return self.room_delete(scope, &id, rev).await;
            }
            _ => return Ok(session::stale()),
        };
        let Some(ticket) = self.tickets.find(scope, &id, staff).await? else {
            return Ok(session::denied());
        };
        if ticket.revision != revision {
            return Ok(view::refresh(&id));
        }
        self.change(scope, staff, &ticket, action).await
    }

    async fn change(
        &self,
        scope: &Scope,
        staff: bool,
        ticket: &Ticket,
        action: Action<'_>,
    ) -> sqlx::Result<Reply> {
        if !ticket.allows(scope, staff, action) {
            return Ok(session::denied());
        }
        if !self.tickets.change(scope, ticket, action).await? {
            return Ok(if matches!(action, Action::Reopen) {
                view::conflict()
            } else {
                view::refresh(&ticket.id)
            });
        }
        if matches!(
            action,
            Action::Message(_) | Action::Answer(_) | Action::Close | Action::Reopen
        ) {
            self.alerts.notify(scope, Some(ticket));
        }
        self.read(scope, staff, &ticket.id, 0).await
    }
}

/// Whether a role is pinned as a ticket-channel staff role, either by the
/// active template configuration or by any channel ticket not yet removed.
/// Used by verification and role setup to reserve these roles.
pub(super) async fn staff_role_reserved(
    pool: &AnyPool,
    server: &torero::ids::ServerId,
    role: &torero::ids::MatadorId,
) -> sqlx::Result<bool> {
    let raw =
        sqlx::query_scalar::<_, String>("SELECT template FROM support_desks WHERE server_id=$1")
            .bind(server.as_str())
            .fetch_optional(pool)
            .await?;
    if let Some(raw) = raw {
        let Ok(template) = serde_json::from_str::<Template>(&raw) else {
            // Fail closed: an unreadable template can hide a reservation.
            return Ok(true);
        };
        if template
            .rooms
            .as_ref()
            .is_some_and(|config| &config.staff == role)
        {
            return Ok(true);
        }
    }
    sqlx::query_scalar::<_, i64>(
        "SELECT CAST(1 AS BIGINT) FROM ticket_channels WHERE server_id=$1 AND staff_role=$2 AND (state <> 'removed' OR exported IS NOT NULL) LIMIT 1",
    )
    .bind(server.as_str())
    .bind(role.as_str())
    .fetch_optional(pool)
    .await
    .map(|row| row.is_some())
}

/// All ticket staff roles pinned for a server, in one query batch: the active
/// template configuration plus every channel ticket not yet removed. Pickers
/// use this to avoid one query per role. A malformed template fails closed as
/// an error rather than hiding a reservation.
pub(super) async fn staff_roles_reserved(
    pool: &AnyPool,
    server: &torero::ids::ServerId,
) -> sqlx::Result<std::collections::HashSet<String>> {
    let mut reserved = std::collections::HashSet::new();
    let raw =
        sqlx::query_scalar::<_, String>("SELECT template FROM support_desks WHERE server_id=$1")
            .bind(server.as_str())
            .fetch_optional(pool)
            .await?;
    if let Some(raw) = raw {
        let template = serde_json::from_str::<Template>(&raw)
            .map_err(|_| sqlx::Error::Protocol("invalid desk template".into()))?;
        if let Some(config) = template.rooms {
            reserved.insert(config.staff.as_str().to_owned());
        }
    }
    let rows = sqlx::query_scalar::<_, String>(
        "SELECT DISTINCT staff_role FROM ticket_channels WHERE server_id=$1 AND (state <> 'removed' OR exported IS NOT NULL)",
    )
    .bind(server.as_str())
    .fetch_all(pool)
    .await?;
    reserved.extend(rows);
    Ok(reserved)
}
