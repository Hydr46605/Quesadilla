mod view;

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::Mutex;
use tokio::time::{Instant, timeout};
use torero::events::InteractionKind;
use torero::ids::{MatadorId, ServerId};
use torero::{Context, Reply, Result, Router};

use super::{Greeting, Kind, OPEN, Store, definition};
use crate::app::ui;
use crate::config::ServerSettings;

fn expired() -> Reply {
    ui::note(
        "This panel is out of date",
        "Open /config again to see the latest settings.",
    )
}

fn unavailable() -> Reply {
    ui::note(
        "I couldn't check your settings",
        "Reopen /config before making another change.",
    )
}
const LIFETIME: Duration = Duration::from_secs(300);
type Owner = (ServerId, MatadorId);

pub(super) struct Panel {
    settings: Arc<ServerSettings>,
    store: Store,
    sessions: Mutex<HashMap<Owner, Session>>,
}

struct Session {
    channel: MatadorId,
    nonce: MatadorId,
    expires: Instant,
    screen: Screen,
}

enum Screen {
    Home,
    Preview(Greeting),
    Invalid(Greeting),
    Form(Greeting, String),
    Pause(Greeting),
}

impl Panel {
    pub fn register(
        router: &mut Router,
        store: Store,
        settings: Arc<ServerSettings>,
    ) -> Result<()> {
        let panel = Arc::new(Self {
            settings,
            store,
            sessions: Mutex::default(),
        });
        let handler = move |ctx: Context| {
            let panel = panel.clone();
            async move {
                timeout(Duration::from_secs(2), panel.handle(&ctx))
                    .await
                    .unwrap_or_else(|_| Ok(unavailable()))
            }
        };
        router.command(definition(), handler.clone())?;
        router.button(OPEN, handler.clone())?;
        router.button("cfg", handler.clone())?;
        router.form("cfg", handler)?;
        Ok(())
    }

    async fn handle(&self, ctx: &Context) -> Result<Reply> {
        let ids = ctx.ids();
        let (Some(server), Some(person), Some(channel)) =
            (&ids.server_id, &ids.person_id, &ids.channel_id)
        else {
            return Ok(ui::note(
                "Server channel needed",
                "Open /config where you want to send greetings.",
            ));
        };
        if !self.settings.admins.permits(server, person) {
            return Ok(ui::note(
                "Admin access needed",
                "Ask a server admin to set up greetings here.",
            ));
        }
        let owner = (server.clone(), person.clone());
        if ctx.kind() == Some(InteractionKind::Chat) {
            return self.home(ctx, owner, channel, false).await;
        }
        if ctx.name() == Some(OPEN) {
            return self.home(ctx, owner, channel, true).await;
        }
        let Some((action, nonce)) = ctx.component_argument().and_then(|id| id.split_once(':'))
        else {
            return Ok(expired());
        };
        let button = ctx.kind() == Some(InteractionKind::Button);
        let Some(screen) = self.take(&owner, channel, nonce, button).await else {
            return Ok(expired());
        };
        let id = ctx.interaction_id();
        let (next, reply) = match (screen, action, button) {
            (Screen::Home, "welcome" | "goodbye", true) => {
                let kind = if action == "welcome" {
                    Kind::Welcome
                } else {
                    Kind::Goodbye
                };
                let Ok(current) = self.store.read(server, kind).await else {
                    return Ok(unavailable());
                };
                let greeting = current.unwrap_or_else(|| kind.preset(channel));
                self.preview(ctx, greeting, None)?
            }
            (Screen::Preview(greeting) | Screen::Invalid(greeting), "edit", true) => {
                (Screen::Form(greeting, nonce.to_owned()), view::editor(id)?)
            }
            (Screen::Form(mut greeting, _), "submit", false) => {
                let error = greeting
                    .set_text(
                        ctx.text_option("title").unwrap_or_default(),
                        ctx.text_option("body").unwrap_or_default(),
                    )
                    .err();
                self.preview(ctx, greeting, error)?
            }
            (Screen::Preview(mut greeting), "style", true) => {
                greeting.cycle_style(&self.settings);
                self.preview(ctx, greeting, None)?
            }
            (Screen::Preview(greeting), "pause", true) if greeting.enabled => {
                let reply = view::pause(id, &greeting)?;
                (Screen::Pause(greeting), reply)
            }
            (Screen::Pause(greeting), "back", true) => self.preview(ctx, greeting, None)?,
            (Screen::Preview(_) | Screen::Invalid(_), "home", true) => {
                return self.home(ctx, owner, channel, true).await;
            }
            (Screen::Preview(mut greeting), "save", true) => {
                greeting.channel = channel.clone();
                greeting.enabled = true;
                return self.commit(server, &greeting).await;
            }
            (Screen::Pause(greeting), "confirm", true) => {
                // Discard unsaved edits. Pausing changes only the previously saved state.
                let Ok(Some(mut saved)) = self.store.read(server, greeting.kind).await else {
                    return Ok(unavailable());
                };
                if saved.revision != greeting.revision {
                    return Ok(expired());
                }
                saved.enabled = false;
                return self.commit(server, &saved).await;
            }
            _ => return Ok(expired()),
        };
        self.remember(owner, channel, id, next).await;
        Ok(reply)
    }

    async fn home(
        &self,
        ctx: &Context,
        owner: Owner,
        channel: &MatadorId,
        update: bool,
    ) -> Result<Reply> {
        let Ok((welcome, goodbye)) = tokio::try_join!(
            self.store.read(&owner.0, Kind::Welcome),
            self.store.read(&owner.0, Kind::Goodbye)
        ) else {
            return Ok(unavailable());
        };
        let id = ctx.interaction_id();
        let reply = view::home(id, channel, welcome.as_ref(), goodbye.as_ref())?;
        self.remember(owner, channel, id, Screen::Home).await;
        Ok(if update { reply.update() } else { reply })
    }

    fn preview(
        &self,
        ctx: &Context,
        greeting: Greeting,
        error: Option<&str>,
    ) -> Result<(Screen, Reply)> {
        let reply = view::preview(&self.settings, ctx, &greeting, error)?;
        let screen = if error.is_some() {
            Screen::Invalid(greeting)
        } else {
            Screen::Preview(greeting)
        };
        Ok((screen, reply))
    }

    async fn commit(&self, server: &ServerId, greeting: &Greeting) -> Result<Reply> {
        match self.store.save(server, greeting).await {
            Ok(true) => Ok(view::saved(greeting)),
            Ok(false) => Ok(expired()),
            Err(_) => Ok(unavailable()),
        }
    }

    async fn remember(&self, owner: Owner, channel: &MatadorId, id: &MatadorId, screen: Screen) {
        let now = Instant::now();
        let mut sessions = self.sessions.lock().await;
        sessions.retain(|_, session| session.expires > now);
        sessions.insert(
            owner,
            Session {
                channel: channel.clone(),
                nonce: id.clone(),
                expires: now + LIFETIME,
                screen,
            },
        );
    }

    async fn take(
        &self,
        owner: &Owner,
        channel: &MatadorId,
        nonce: &str,
        button: bool,
    ) -> Option<Screen> {
        let mut sessions = self.sessions.lock().await;
        let session = sessions.get(owner)?;
        if session.channel != *channel || session.expires <= Instant::now() {
            return None;
        }
        // Closing a native form emits no event. The underlying preview stays usable
        // until either it or the latest form consumes the draft.
        let expected = match (&session.screen, button) {
            (Screen::Form(_, preview), true) => preview.as_str(),
            (Screen::Form(_, _), false) | (_, true) => session.nonce.as_str(),
            _ => return None,
        };
        if nonce != expected {
            return None;
        }
        Some(match (sessions.remove(owner)?.screen, button) {
            (Screen::Form(draft, _), true) => Screen::Preview(draft),
            (screen, _) => screen,
        })
    }
}
