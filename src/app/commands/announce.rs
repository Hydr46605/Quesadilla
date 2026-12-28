use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::Mutex;
use tokio::time::Instant;
use torero::components::{Button, Card, ComponentId, Form, FormField};
use torero::events::InteractionKind;
use torero::ids::{MatadorId, ServerId};
use torero::{Command, Context, Reply, Router};

use crate::error::{QuesadillaError, Result};

const MAX_SERVERS: usize = 128;
const STEP_LIFETIME: Duration = Duration::from_secs(300);
const FORM: &str = "announce-draft";
const POST: &str = "announce-post";
const CANCEL: &str = "announce-cancel";
const UNAVAILABLE: &str = "No active announcement here. Start again with /announce.";

/// Each configured server has one publisher and one pending form or preview.
#[derive(Default)]
pub struct Announcers(HashMap<ServerId, MatadorId>);

impl Announcers {
    pub fn parse(value: &str) -> Result<Self> {
        let mut assignments = HashMap::new();
        for pair in value.split(',') {
            let (server, person) = pair.split_once(':').ok_or_else(invalid_assignment)?;
            let server = ServerId::parse(server).map_err(|_| invalid_assignment())?;
            let person = MatadorId::parse(person).map_err(|_| invalid_assignment())?;
            if assignments.len() == MAX_SERVERS || assignments.insert(server, person).is_some() {
                return Err(invalid_assignment());
            }
        }
        Ok(Self(assignments))
    }

    pub fn enabled(&self) -> bool {
        !self.0.is_empty()
    }
}

fn invalid_assignment() -> QuesadillaError {
    QuesadillaError::InvalidConfiguration {
        name: "MATADOR_ANNOUNCERS",
        reason: format!(
            "expected up to {MAX_SERVERS} comma-separated server_id:person_id pairs, one per server"
        ),
    }
}

pub(super) fn register(router: &mut Router, announcers: Announcers) -> torero::Result<()> {
    if !announcers.enabled() {
        return Ok(());
    }
    let publisher = Arc::new(Publisher {
        announcers,
        pending: Mutex::new(HashMap::new()),
    });
    let handler = move |context: Context| {
        let publisher = Arc::clone(&publisher);
        async move { Ok(publisher.handle(&context).await) }
    };
    let command = Command::chat(
        "announce",
        "Preview and post a channel notice (authorized publishers only)",
    );
    router.command(command, handler.clone())?;
    router.form(FORM, handler.clone())?;
    router.button(POST, handler.clone())?;
    router.button(CANCEL, handler)?;
    Ok(())
}

struct Publisher {
    announcers: Announcers,
    pending: Mutex<HashMap<ServerId, Pending>>,
}

struct Pending {
    channel: MatadorId,
    interaction: MatadorId,
    expires: Instant,
    step: Step,
}

enum Step {
    Editing,
    Preview(Card),
}

impl Publisher {
    fn authorized_scope<'a>(&self, ctx: &'a Context) -> Option<(&'a ServerId, &'a MatadorId)> {
        let ids = ctx.ids();
        let server = ids.server_id.as_ref()?;
        let publisher = self.announcers.0.get(server)?;
        if publisher != ids.person_id.as_ref()? {
            return None;
        }
        Some((server, ids.channel_id.as_ref()?))
    }

    async fn handle(&self, ctx: &Context) -> Reply {
        let Some((server, channel)) = self.authorized_scope(ctx) else {
            return Reply::private_message(
                "Only the configured publisher can post in a server channel.",
            );
        };
        let mut pending = self.pending.lock().await;
        let now = Instant::now();
        pending.retain(|_, draft| draft.expires > now);
        if ctx.kind() == Some(InteractionKind::Chat) {
            pending.insert(
                server.clone(),
                Pending::new(channel, ctx.interaction_id(), Step::Editing),
            );
            return editor(ctx.interaction_id());
        }
        let Some(draft) = pending
            .get_mut(server)
            .filter(|draft| draft.matches(ctx, channel))
        else {
            return Reply::private_message(UNAVAILABLE);
        };
        // Consume before sending: a second click cannot produce another public response.
        match draft.advance(ctx) {
            Outcome::Keep(reply) => reply,
            Outcome::Remove(reply) => {
                pending.remove(server);
                reply
            }
        }
    }
}

enum Outcome {
    Keep(Reply),
    Remove(Reply),
}

impl Pending {
    fn new(channel: &MatadorId, interaction: &MatadorId, step: Step) -> Self {
        Self {
            channel: channel.clone(),
            interaction: interaction.clone(),
            expires: Instant::now() + STEP_LIFETIME,
            step,
        }
    }

    fn matches(&self, ctx: &Context, channel: &MatadorId) -> bool {
        self.channel == *channel && ctx.component_argument() == Some(self.interaction.as_str())
    }

    fn advance(&mut self, ctx: &Context) -> Outcome {
        let action = ctx
            .name()
            .and_then(|name| name.split_once(':'))
            .map(|(prefix, _)| prefix);
        match (&self.step, ctx.kind(), action) {
            (Step::Editing, Some(InteractionKind::Form), Some(FORM)) => self.submit(ctx),
            (Step::Preview(card), Some(InteractionKind::Button), Some(POST)) => Outcome::Remove(
                Reply::public_message("Announcement")
                    .without_previews()
                    .with_card(card.clone()),
            ),
            (Step::Preview(_), Some(InteractionKind::Button), Some(CANCEL)) => {
                Outcome::Remove(Reply::private_message("Draft discarded.").update())
            }
            _ => Outcome::Keep(Reply::private_message(UNAVAILABLE)),
        }
    }

    fn submit(&mut self, ctx: &Context) -> Outcome {
        let card = match notice(ctx) {
            Ok(card) => card,
            Err(reason) => return Outcome::Remove(Reply::private_message(reason)),
        };
        self.interaction = ctx.interaction_id().clone();
        self.expires = Instant::now() + STEP_LIFETIME;
        self.step = Step::Preview(card.clone());
        Outcome::Keep(preview(&self.interaction, card))
    }
}

fn notice(ctx: &Context) -> std::result::Result<Card, &'static str> {
    let title = ctx.text_option("title").unwrap_or_default().trim();
    let body = ctx
        .text_option("body")
        .unwrap_or_default()
        .trim()
        .replace("\r\n", "\n");
    let text = body.as_str();
    if !(1..=80).contains(&title.chars().count()) || title.chars().any(char::is_control) {
        return Err("Use a one-line title of 1 to 80 characters. Start again with /announce.");
    }
    if !(1..=1000).contains(&text.chars().count())
        || text.chars().any(|c| c.is_control() && c != '\n')
    {
        return Err("Use a message of 1 to 1000 characters. Start again with /announce.");
    }
    if title.contains('@') || text.contains('@') {
        return Err("Announcements cannot contain @ or mentions. Start again with /announce.");
    }
    Ok(Card::new()
        .title(title)
        .text(text)
        .color("#2964be")
        .expect("static announcement color"))
}

fn editor(id: &MatadorId) -> Reply {
    let fields = vec![
        FormField::new(component("title"), "Title (up to 80 characters)", false)
            .expect("static title field"),
        FormField::new(component("body"), "Message (up to 1000, no mentions)", true)
            .expect("static body field"),
    ];
    let form = Form::new(
        component(&format!("{FORM}:{id}")),
        "Draft an announcement",
        fields,
    )
    .expect("two named announcement fields");
    Reply::default().with_form(form)
}

fn preview(id: &MatadorId, card: Card) -> Reply {
    let post = Button::main_action(component(&format!("{POST}:{id}")), "Post to this channel")
        .expect("static post label");
    let cancel = Button::action(component(&format!("{CANCEL}:{id}")), "Discard")
        .expect("static discard label");
    Reply::private_message("Preview only. Confirm within five minutes to post here.")
        .without_previews()
        .with_card(card)
        .with_button(post)
        .with_button(cancel)
}

fn component(name: &str) -> ComponentId {
    ComponentId::parse(name).expect("static name with optional decimal interaction ID")
}
