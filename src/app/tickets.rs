mod alerts;
mod editor;
mod faq;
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
}

enum Prompt {
    Article(faq::Edit),
    Answer(String, i64, faq::Article),
    New(Intake),
    Edit(i64, editor::Edit),
    Note(String, i64),
    Reply(String, i64),
    Close(String, i64),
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
            return matches!(action, Action::Reopen) && (owner || staff);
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
        alerts: alerts::Alerts::start(pool.clone(), settings.clone(), client),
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
    async fn handle(&self, ctx: &Context, scope: &Scope) -> sqlx::Result<Reply> {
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
            [""] => self.list(scope, staff, "mine", false, 0).await,
            ["list", mode, status @ ("open" | "closed"), page] => {
                let Ok(page) = page.parse::<u32>() else {
                    return Ok(session::stale());
                };
                self.list(scope, staff, mode, *status == "closed", page)
                    .await
            }
            ["settings"] if admin => Ok(self
                .settings
                .navigation
                .show(ctx, self.settings_view(scope).await?)),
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
