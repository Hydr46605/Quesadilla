mod store;
mod view;

use std::sync::Arc;
use std::time::Duration;

use sqlx::AnyPool;
use tokio::time::timeout;
use torero::events::InteractionKind;
use torero::{Command, Context, Reply, Result, Router};

use self::store::{Ticket, Tickets};
use super::session::{self, Pending, Scope};
use crate::config::ServerSettings;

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
}

enum Prompt {
    New,
    Reply(String, i64),
    Close(String, i64),
}

#[derive(Clone, Copy)]
enum Action<'a> {
    Message(&'a str),
    Claim,
    Release,
    Close,
    Reopen,
}

impl Action<'_> {
    fn key(self) -> &'static str {
        match self {
            Self::Message(_) => "message",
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
            return matches!(action, Action::Reopen) && (owner || staff);
        }
        match action {
            Action::Claim => staff && !owner && self.assigned.is_none(),
            Action::Release => staff && !owner && self.assigned.is_some(),
            Action::Close => owner || staff && assigned,
            Action::Message(_) => owner || staff && assigned,
            Action::Reopen => false,
        }
    }
}

pub(super) fn register(
    router: &mut Router,
    settings: Arc<ServerSettings>,
    pool: AnyPool,
) -> Result<()> {
    let lang = settings.languages.clone();
    let service = Arc::new(Desk {
        settings,
        tickets: Tickets(pool),
        pending: Pending::new(),
    });
    let handler = lang.wrap(move |ctx: Context| {
        let service = service.clone();
        async move {
            let Some(scope) = Scope::current(&ctx, &service.settings) else {
                return Ok(session::denied());
            };
            let staff = service.settings.admins.permits(ctx.ids());
            let reply =
                match timeout(Duration::from_secs(3), service.handle(&ctx, &scope, staff)).await {
                    Ok(Ok(reply)) => reply,
                    _ => session::uncertain(),
                };
            Ok(reply)
        }
    });
    router.command(command(), handler.clone())?;
    router.button("desk", handler.clone())?;
    router.form("desk", handler)?;
    Ok(())
}

impl Desk {
    async fn handle(&self, ctx: &Context, scope: &Scope, staff: bool) -> sqlx::Result<Reply> {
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
        match args.as_slice() {
            [""] => self.list(scope, staff, false, false, 0).await,
            ["list", mode, status, page] => {
                let (queue, closed, page) = match (*mode, *status, page.parse::<u32>()) {
                    ("mine" | "queue", "open" | "closed", Ok(n)) => {
                        (*mode == "queue", *status == "closed", n)
                    }
                    _ => return Ok(session::stale()),
                };
                self.list(scope, staff, queue, closed, page).await
            }
            ["settings"] if staff => self.settings_view(scope).await,
            ["intake", rev] if staff => {
                let Ok(rev) = rev.parse::<i64>() else {
                    return Ok(session::stale());
                };
                if !self.tickets.intake(scope, rev).await? {
                    return Ok(session::stale());
                }
                self.settings_view(scope).await
            }
            ["new"] => {
                if !self.tickets.policy(scope).await?.0
                    || !self.tickets.list(scope, false, false, 0).await?.is_empty()
                {
                    return Ok(view::conflict());
                }
                if !self.pending.offer(scope, ctx, Prompt::New).await {
                    return Ok(session::stale());
                }
                Ok(view::form(ctx, true))
            }
            ["confirm", nonce] => self.submit(ctx, scope, staff, nonce, false).await,
            ["cancel", nonce] => {
                let Some(Prompt::Close(id, _)) = self.pending.take(scope, nonce).await else {
                    return Ok(session::stale());
                };
                self.read(scope, staff, &id, 0).await
            }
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
                    view::form(ctx, false)
                })
            }
            _ => Ok(session::denied()),
        }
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
            Prompt::New if form => {
                let (Some(subject), Some(body)) = (
                    session::input(ctx, "subject", 64).filter(|s| !s.contains('\n')),
                    body,
                ) else {
                    return Ok(view::invalid());
                };
                if !self.tickets.create(scope, nonce, subject, body).await? {
                    return Ok(view::conflict());
                }
                return self.read(scope, staff, nonce, 0).await;
            }
            Prompt::Reply(id, rev) if form => {
                let Some(body) = body else {
                    return Ok(view::invalid());
                };
                (id, rev, Action::Message(body))
            }
            Prompt::Close(id, rev) if !form => (id, rev, Action::Close),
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
        self.read(scope, staff, &ticket.id, 0).await
    }
}
