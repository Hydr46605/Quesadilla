mod channels;
mod first;
mod hub;
mod setup;
mod view;

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::Mutex;
use tokio::time::{Instant, timeout};
use torero::events::InteractionKind;
use torero::ids::{MatadorId, ServerId};
use torero::{Context, Reply, Result, Router};

use self::setup::{Plan, Step};
use super::{Greeting, Kind, OPEN, SETUP, Store, definition, icons};
use crate::app::icon::Icons;
use crate::app::language::{Language, tr};
use crate::app::ui;
use crate::config::ServerSettings;

fn expired() -> Reply {
    ui::note(
        tr(
            "This panel is out of date",
            "Questa schermata non è più valida",
        ),
        tr(
            "Open /setup or /config again. No new changes were saved.",
            "Riapri /setup o /config. Non ho applicato altre modifiche.",
        ),
    )
}

fn unavailable() -> Reply {
    ui::note(
        tr(
            "I couldn't check your settings",
            "Non riesco a leggere le impostazioni",
        ),
        tr(
            "Reopen /setup or /config to check what was saved.",
            "Riapri /setup o /config per verificare cosa è stato salvato.",
        ),
    )
}
const LIFETIME: Duration = Duration::from_secs(300);
type Owner = (ServerId, MatadorId);

pub(super) struct Panel {
    settings: Arc<ServerSettings>,
    store: Store,
    icons: icons::Queue,
    sessions: Mutex<HashMap<Owner, Session>>,
}

struct Session {
    channel: MatadorId,
    nonce: MatadorId,
    expires: Instant,
    screen: Screen,
    plan: Option<Plan>,
}

enum Screen {
    Home,
    Language(setup::Origin, Language),
    Setup(Step),
    Preview(Greeting),
    Invalid(Greeting),
    Form(Greeting, String, Editor),
    Channels(Greeting, channels::Page),
    Pause(Greeting),
}

enum Editor {
    Text,
    Image,
}

impl Panel {
    fn icons_for(&self, server: &ServerId) -> Icons {
        Icons::lookup(Some(&self.settings.admins.directory), Some(server))
    }

    pub fn register(
        router: &mut Router,
        store: Store,
        settings: Arc<ServerSettings>,
    ) -> Result<icons::Installer> {
        let languages = settings.languages.clone();
        store.attach_languages(&languages);
        let (icons, installer) = icons::Installer::new(store.clone(), settings.clone());
        let panel = Arc::new(Self {
            settings,
            store,
            icons,
            sessions: Mutex::default(),
        });
        let handler = languages.wrap(move |ctx: Context| {
            let panel = panel.clone();
            async move {
                timeout(Duration::from_secs(2), panel.handle(&ctx))
                    .await
                    .unwrap_or_else(|_| Ok(unavailable()))
            }
        });
        router.command(definition(), handler.clone())?;
        router.command(super::setup(), handler.clone())?;
        router.button(SETUP, handler.clone())?;
        router.button("setup-icons", handler.clone())?;
        router.button(OPEN, handler.clone())?;
        router.button("cfg", handler.clone())?;
        router.menu("cfg", handler.clone())?;
        router.form("cfg", handler)?;
        Ok(installer)
    }

    async fn handle(&self, ctx: &Context) -> Result<Reply> {
        let ids = ctx.ids();
        let (Some(server), Some(person), Some(channel)) =
            (&ids.server_id, &ids.person_id, &ids.channel_id)
        else {
            return Ok(ui::note(
                tr("Server channel needed", "Serve un canale del server"),
                tr(
                    "Open /setup or /config in a server channel.",
                    "Apri /setup o /config in un canale del server.",
                ),
            ));
        };
        if !self.settings.admins.permits(ids)
            && !crate::app::guard::can_setup(&self.store.pool(), &self.settings, ids).await
        {
            if self.settings.admins.public {
                return Ok(ui::note(tr("Cannot verify access", "Verifica non riuscita"),
                    tr("Ask the owner to run /setup in a server channel. Check /permissions if Matador did not send admin access.",
                       "Chiedi al proprietario di usare /setup in un canale del server. Controlla /permissions se Matador non ha inviato i permessi."))
                    .with_button(ui::button("utility-permissions",tr("Your permissions", "I tuoi permessi"))));
            }
            return Ok(ui::note(
                tr("Admin access needed", "Serve un amministratore"),
                tr(
                    "Ask a server admin to set up Quesadilla here.",
                    "Chiedi a un amministratore del server di configurare Quesadilla.",
                ),
            ));
        }
        let owner = (server.clone(), person.clone());
        if ctx.name() == Some("setup-icons") {
            return self
                .offer_icons(ctx, owner, channel, Step::Icons(setup::Origin::Setup))
                .await;
        }
        if matches!(ctx.name(), Some("setup" | SETUP)) {
            if self.settings.admins.public {
                return self.enter(ctx, owner, channel).await;
            }
            return self.start(ctx, owner, channel).await;
        }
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
        let menu = ctx.kind() == Some(InteractionKind::Menu);
        if menu != (action == "destination") {
            return Ok(expired());
        }
        let Some((screen, plan)) = self.take(&owner, channel, nonce, button || menu).await else {
            return Ok(expired());
        };
        let id = ctx.interaction_id();
        if let Screen::Setup(step) = screen {
            if !button {
                return Ok(expired());
            }
            return self.advance(ctx, owner, channel, step, action).await;
        }
        if plan.is_some() {
            if matches!(action, "save" | "here" | "pause" | "confirm") {
                return Ok(expired());
            }
            if button && action == "cancel" {
                return Ok(setup::cancel());
            }
            if button
                && matches!(action, "forward" | "home")
                && let Some(plan) = plan
            {
                let draft = match screen {
                    Screen::Preview(g) => g,
                    Screen::Invalid(g) if action == "home" => g,
                    _ => return Ok(expired()),
                };
                if action == "forward" {
                    return self.proceed(ctx, owner, channel, plan, draft).await;
                }
                if plan.editing_review {
                    return self.review(ctx, owner, channel, plan).await;
                }
                return self.destination(ctx, owner, channel, draft, plan).await;
            }
        }
        let preview = |g, error| self.preview(ctx, g, error, plan.as_ref());
        let (next, reply) = match (screen, action, button) {
            (Screen::Home, "language", true) => {
                return self
                    .pick_language(ctx, owner, channel, setup::Origin::Settings)
                    .await;
            }
            (Screen::Language(origin, previous), _, true) => {
                let language = if action == "back" {
                    Language::current()
                } else {
                    let Some(language) = Language::parse(action) else {
                        return Ok(expired());
                    };
                    match self.store.set_language(server, previous, language).await {
                        Ok(true) => language,
                        Ok(false) => return Ok(expired()),
                        Err(_) => return Ok(unavailable()),
                    }
                };
                return language
                    .scope(async {
                        match origin {
                            setup::Origin::Setup => self.start(ctx, owner, channel).await,
                            setup::Origin::Settings => self.home(ctx, owner, channel, true).await,
                        }
                    })
                    .await;
            }
            (Screen::Home, "icons", true) => {
                return self
                    .offer_icons(ctx, owner, channel, Step::Icons(setup::Origin::Settings))
                    .await;
            }
            (Screen::Home, "welcome" | "goodbye", true) => {
                return self.open_greeting(ctx, owner, channel, action, None).await;
            }
            (Screen::Preview(g), "channels", true) => {
                channels::choose(&self.settings, ctx, g, 0, None)?
            }
            (Screen::Channels(g, page), "prev" | "next", true) => {
                let Some(index) = page.adjacent(action) else {
                    return Ok(expired());
                };
                channels::choose(
                    &self.settings,
                    ctx,
                    g,
                    index,
                    plan.as_ref().filter(|_| page.guided),
                )?
            }
            (Screen::Channels(mut g, page), "destination", false) => {
                let Some(selected) = page.selection(ctx.values()) else {
                    return Ok(expired());
                };
                if !channels::available(&self.settings, server, channel, selected) {
                    return Ok(channels::missing());
                }
                g.channel = selected.clone();
                preview(g, None)?
            }
            (Screen::Channels(g, page), "use", true)
                if page.guided
                    && channels::available(&self.settings, server, channel, &g.channel) =>
            {
                preview(g, None)?
            }
            (Screen::Channels(g, page), "back", true) if page.guided => {
                let Some(plan) = plan else {
                    return Ok(expired());
                };
                return self.previous(ctx, owner, channel, plan, g).await;
            }
            (Screen::Channels(g, _), "back", true) => preview(g, None)?,
            (Screen::Preview(greeting) | Screen::Invalid(greeting), "edit", true) => (
                Screen::Form(greeting, nonce.to_owned(), Editor::Text),
                view::editor(id)?,
            ),
            (Screen::Preview(g) | Screen::Invalid(g), "image", true) => (
                Screen::Form(g, nonce.to_owned(), Editor::Image),
                ui::image_form(view::control("picture", id)?, true),
            ),
            (Screen::Form(mut g, _, Editor::Image), "picture", false) => {
                let error = g
                    .set_picture(ctx.text_option("picture").unwrap_or_default())
                    .err();
                preview(g, error)?
            }
            (Screen::Form(mut greeting, _, Editor::Text), "submit", false) => {
                let error = greeting
                    .set_text(
                        ctx.text_option("title").unwrap_or_default(),
                        ctx.text_option("body").unwrap_or_default(),
                    )
                    .err();
                preview(greeting, error)?
            }
            (Screen::Preview(mut greeting), "style", true) => {
                greeting.cycle_style(&self.settings);
                preview(greeting, None)?
            }
            (Screen::Preview(greeting), "pause", true) if greeting.enabled => {
                let reply = view::pause(id, greeting.kind)?;
                (Screen::Pause(greeting), reply)
            }
            (Screen::Pause(greeting), "back", true) => preview(greeting, None)?,
            (Screen::Preview(_) | Screen::Invalid(_), "home", true) => {
                return self.home(ctx, owner, channel, true).await;
            }
            (Screen::Preview(mut greeting), "save" | "here", true) => {
                if action == "here" {
                    greeting.channel = channel.clone();
                }
                if !channels::available(&self.settings, server, channel, &greeting.channel) {
                    return Ok(channels::missing());
                }
                greeting.enabled = true;
                return self.commit(server, channel, &greeting).await;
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
                return self.commit(server, channel, &saved).await;
            }
            _ => return Ok(expired()),
        };
        self.remember(owner, channel, id, next, plan).await;
        Ok(reply)
    }

    async fn pick_language(
        &self,
        ctx: &Context,
        owner: Owner,
        channel: &MatadorId,
        origin: setup::Origin,
    ) -> Result<Reply> {
        let id = ctx.interaction_id();
        let reply = view::language(id, self.settings.arrival_art.as_deref())?;
        self.remember(
            owner,
            channel,
            id,
            Screen::Language(origin, Language::current()),
            None,
        )
        .await;
        Ok(self.settings.navigation.private_page(ctx, reply))
    }

    async fn open_greeting(
        &self,
        ctx: &Context,
        owner: Owner,
        channel: &MatadorId,
        action: &str,
        plan: Option<Plan>,
    ) -> Result<Reply> {
        let kind = if action == "welcome" {
            Kind::Welcome
        } else {
            Kind::Goodbye
        };
        let greeting = match plan.as_ref().and_then(|p| p.draft(kind)) {
            Some(draft) => draft.clone(),
            None => match self.store.read(&owner.0, kind).await {
                Ok(saved) => saved.unwrap_or_else(|| kind.preset(channel)),
                Err(_) => return Ok(unavailable()),
            },
        };
        let (screen, reply) = self.preview(ctx, greeting, None, plan.as_ref())?;
        self.remember(owner, channel, ctx.interaction_id(), screen, plan)
            .await;
        Ok(reply)
    }

    async fn saved_greetings(
        &self,
        server: &ServerId,
    ) -> crate::error::Result<(Option<Greeting>, Option<Greeting>)> {
        tokio::try_join!(
            self.store.read(server, Kind::Welcome),
            self.store.read(server, Kind::Goodbye)
        )
    }

    async fn home(
        &self,
        ctx: &Context,
        owner: Owner,
        channel: &MatadorId,
        update: bool,
    ) -> Result<Reply> {
        let Ok((welcome, goodbye)) = self.saved_greetings(&owner.0).await else {
            return Ok(unavailable());
        };
        let id = ctx.interaction_id();
        let reply = view::home(
            id,
            self.settings.settings_art.as_deref(),
            welcome.as_ref(),
            goodbye.as_ref(),
            &self.icons_for(&owner.0),
            |dest| channels::label(&self.settings, &owner.0, channel, dest),
        )?;
        self.remember(owner, channel, id, Screen::Home, None).await;
        Ok(if update { reply.update() } else { reply })
    }

    fn preview(
        &self,
        ctx: &Context,
        greeting: Greeting,
        error: Option<&str>,
        plan: Option<&Plan>,
    ) -> Result<(Screen, Reply)> {
        let reply = view::preview(&self.settings, ctx, &greeting, error, plan)?;
        let screen = if error.is_some() {
            Screen::Invalid(greeting)
        } else {
            Screen::Preview(greeting)
        };
        Ok((screen, reply))
    }

    async fn commit(
        &self,
        server: &ServerId,
        channel: &MatadorId,
        greeting: &Greeting,
    ) -> Result<Reply> {
        match self.store.save(server, greeting).await {
            Ok(true) => Ok(view::saved(
                greeting,
                &channels::label(&self.settings, server, channel, &greeting.channel),
                &self.icons_for(server),
            )),
            Ok(false) => Ok(expired()),
            Err(_) => Ok(unavailable()),
        }
    }

    async fn remember(
        &self,
        owner: Owner,
        channel: &MatadorId,
        id: &MatadorId,
        screen: Screen,
        plan: Option<Plan>,
    ) {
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
                plan,
            },
        );
    }

    async fn take(
        &self,
        owner: &Owner,
        channel: &MatadorId,
        nonce: &str,
        button: bool,
    ) -> Option<(Screen, Option<Plan>)> {
        let mut sessions = self.sessions.lock().await;
        let session = sessions.get(owner)?;
        if session.channel != *channel || session.expires <= Instant::now() {
            return None;
        }
        // Closing a native form emits no event. The underlying preview stays usable
        // until either it or the latest form consumes the draft.
        let expected = match (&session.screen, button) {
            (Screen::Form(_, preview, _), true) => preview.as_str(),
            (Screen::Form(_, _, _), false) | (_, true) => session.nonce.as_str(),
            _ => return None,
        };
        if nonce != expected {
            return None;
        }
        let Session { screen, plan, .. } = sessions.remove(owner)?;
        let screen = match (screen, button) {
            (Screen::Form(draft, _, _), true) => Screen::Preview(draft),
            (screen, _) => screen,
        };
        Some((screen, plan))
    }
}
