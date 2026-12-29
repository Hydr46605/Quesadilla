use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::Mutex;
use tokio::time::Instant;
use torero::components::{Card, Form, FormField};
use torero::events::InteractionKind;
use torero::ids::{MatadorId, ServerId};
use torero::{Command, Context, Reply, Router};

use crate::app::language::{Languages, tr};
use crate::app::ui;
use crate::app::ui::component;
use crate::config::artwork;
use crate::error::{QuesadillaError, Result};

const MAX_SERVERS: usize = 128;
const STEP_LIFETIME: Duration = Duration::from_secs(300);
const FORM: &str = "announce-draft";
const POST: &str = "announce-post";
const CANCEL: &str = "announce-cancel";
const IMAGE: &str = "announce-image";
const PICTURE: &str = "announce-picture";
pub(crate) const OPEN: &str = "open-announcement";
const UNAVAILABLE: &str = "No active announcement here. Start again with /announce.";

/// Each configured server has one publisher and one pending form or preview.
#[derive(Clone, Default)]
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

    pub(crate) fn authorized_scope<'a>(
        &self,
        ctx: &'a Context,
    ) -> Option<(&'a ServerId, &'a MatadorId)> {
        let ids = ctx.ids();
        let server = ids.server_id.as_ref()?;
        if self.0.get(server)? != ids.person_id.as_ref()? {
            return None;
        }
        Some((server, ids.channel_id.as_ref()?))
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

pub(super) fn register(
    router: &mut Router,
    announcers: Arc<Announcers>,
    languages: &Languages,
) -> torero::Result<()> {
    if !announcers.enabled() {
        return Ok(());
    }
    let publisher = Arc::new(Publisher {
        announcers,
        pending: Mutex::new(HashMap::new()),
    });
    let handler = languages.wrap(move |context: Context| {
        let publisher = Arc::clone(&publisher);
        async move { Ok(publisher.handle(&context).await) }
    });
    let command = Command::chat("announce", "Draft and preview a notice for this channel");
    router.command(command, handler.clone())?;
    router.button(OPEN, handler.clone())?;
    router.form(FORM, handler.clone())?;
    router.button(IMAGE, handler.clone())?;
    router.form(PICTURE, handler.clone())?;
    router.button(POST, handler.clone())?;
    router.button(CANCEL, handler)?;
    Ok(())
}

struct Publisher {
    announcers: Arc<Announcers>,
    pending: Mutex<HashMap<ServerId, Pending>>,
}

struct Pending {
    image_form: Option<MatadorId>,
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
    async fn handle(&self, ctx: &Context) -> Reply {
        let Some((server, channel)) = self.announcers.authorized_scope(ctx) else {
            return ui::note(
                tr("Publisher access needed", "Serve il permesso di pubblicare"),
                tr(
                    "Ask this server's publisher to post the notice.",
                    "Chiedi a chi gestisce gli annunci del server di pubblicare il messaggio.",
                ),
            );
        };
        let mut pending = self.pending.lock().await;
        let now = Instant::now();
        pending.retain(|_, draft| draft.expires > now);
        if ctx.kind() == Some(InteractionKind::Chat) || ctx.name() == Some(OPEN) {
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
            return unavailable();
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

fn unavailable() -> Reply {
    ui::note(
        tr("Draft unavailable", "Bozza non disponibile"),
        tr(
            UNAVAILABLE,
            "Non c'è una bozza attiva qui. Riapri /announce.",
        ),
    )
}

enum Outcome {
    Keep(Reply),
    Remove(Reply),
}

impl Pending {
    fn new(channel: &MatadorId, interaction: &MatadorId, step: Step) -> Self {
        Self {
            image_form: None,
            channel: channel.clone(),
            interaction: interaction.clone(),
            expires: Instant::now() + STEP_LIFETIME,
            step,
        }
    }

    fn matches(&self, ctx: &Context, channel: &MatadorId) -> bool {
        let expected = if ctx.kind() == Some(InteractionKind::Form)
            && ctx
                .name()
                .is_some_and(|n| n.split_once(':').is_some_and(|(key, _)| key == PICTURE))
        {
            self.image_form.as_ref()
        } else {
            Some(&self.interaction)
        };
        self.channel == *channel
            && expected.is_some_and(|id| ctx.component_argument() == Some(id.as_str()))
    }

    fn advance(&mut self, ctx: &Context) -> Outcome {
        let action = ctx
            .name()
            .and_then(|name| name.split_once(':'))
            .map(|(prefix, _)| prefix);
        match (&self.step, ctx.kind(), action) {
            (Step::Preview(_), Some(InteractionKind::Button), Some(IMAGE)) => {
                self.image_form = Some(ctx.interaction_id().clone());
                Outcome::Keep(ui::image_form(
                    component(&format!("{PICTURE}:{}", ctx.interaction_id())),
                    false,
                ))
            }
            (Step::Preview(card), Some(InteractionKind::Form), Some(PICTURE)) => {
                self.image_form = None;
                let Some(key) = ctx.text_option("picture").and_then(artwork::media_key) else {
                    return Outcome::Keep(ui::note(
                        tr("Check the image", "Controlla l'immagine"),
                        ui::invalid_image(),
                    ));
                };
                let Ok(card) = card.clone().picture(&key) else {
                    return Outcome::Keep(ui::note(
                        tr("Check the image", "Controlla l'immagine"),
                        ui::invalid_image(),
                    ));
                };
                self.show_preview(ctx, card)
            }
            (Step::Editing, Some(InteractionKind::Form), Some(FORM)) => self.submit(ctx),
            (Step::Preview(card), Some(InteractionKind::Button), Some(POST)) => Outcome::Remove(
                Reply::public_message(tr("Announcement", "Annuncio"))
                    .without_previews()
                    .with_card(card.clone()),
            ),
            (Step::Preview(_), Some(InteractionKind::Button), Some(CANCEL)) => Outcome::Remove(
                ui::note(
                    tr("Draft discarded", "Bozza eliminata"),
                    tr("Nothing was posted.", "Non ho pubblicato nulla."),
                )
                .update(),
            ),
            _ => Outcome::Keep(unavailable()),
        }
    }

    fn submit(&mut self, ctx: &Context) -> Outcome {
        let card = match notice(ctx) {
            Ok(card) => card,
            Err(reason) => {
                return Outcome::Remove(ui::note(
                    tr("Check your draft", "Controlla la bozza"),
                    reason,
                ));
            }
        };
        self.show_preview(ctx, card)
    }

    fn show_preview(&mut self, ctx: &Context, card: Card) -> Outcome {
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
        return Err(tr(
            "Use a one-line title of 1 to 80 characters. Start again with /announce.",
            "Riapri /announce e usa un titolo su una riga, da 1 a 80 caratteri.",
        ));
    }
    if !(1..=1000).contains(&text.chars().count())
        || text.chars().any(|c| c.is_control() && c != '\n')
    {
        return Err(tr(
            "Use a message of 1 to 1000 characters. Start again with /announce.",
            "Riapri /announce e scrivi da 1 a 1000 caratteri.",
        ));
    }
    if title.contains('@') || text.contains('@') {
        return Err(tr(
            "Announcements cannot contain @ or mentions. Start again with /announce.",
            "Riapri /announce e rimuovi @ e menzioni.",
        ));
    }
    Ok(Card::new().title(title).text(text))
}

fn editor(id: &MatadorId) -> Reply {
    let fields = vec![
        FormField::new(
            component("title"),
            tr(
                "Title (up to 80 characters)",
                "Titolo (massimo 80 caratteri)",
            ),
            false,
        )
        .expect("static title field"),
        FormField::new(
            component("body"),
            tr(
                "Message (up to 1000, no mentions)",
                "Testo (massimo 1000, senza menzioni)",
            ),
            true,
        )
        .expect("static body field"),
    ];
    let form = Form::new(
        component(&format!("{FORM}:{id}")),
        tr("Draft an announcement", "Scrivi un annuncio"),
        fields,
    )
    .expect("two named announcement fields");
    Reply::default().with_form(form)
}

fn preview(id: &MatadorId, card: Card) -> Reply {
    let post = ui::primary(&format!("{POST}:{id}"), tr("Post here", "Pubblica qui"));
    let cancel = ui::button(&format!("{CANCEL}:{id}"), tr("Discard", "Scarta"));
    Reply::private_message(tr(
        "Private preview. Post here within 5 minutes or discard the draft.",
        "Anteprima privata. Pubblica in questo canale entro 5 minuti o scarta la bozza.",
    ))
    .without_previews()
    .with_card(card)
    .with_button(post)
    .with_button(cancel)
    .with_button(ui::button(
        &format!("{IMAGE}:{id}"),
        tr("Image", "Immagine"),
    ))
}
