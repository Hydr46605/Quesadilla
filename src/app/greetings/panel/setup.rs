use std::time::Duration;

use tokio::sync::oneshot;
use tokio::time::timeout;
use torero::components::{Button, Card};
use torero::events::InteractionKind;
use torero::ids::MatadorId;
use torero::{Context, Reply, Result};

use super::view::control;
use super::{Greeting, Kind, OPEN, Owner, Panel, Screen, channels, expired, icons, unavailable};
use crate::app::commands::HELP;
use crate::app::greetings::SETUP;
use crate::app::greetings::template::Rendered;
use crate::app::icon::{Icon, Icons};
use crate::app::language::tr;
use crate::app::ui;

pub(super) enum Step {
    Start,
    First(super::first::Checklist),
    Choose(Plan),
    Interlude(Plan),
    Review(Plan),
    Icons(Origin),
    Working(String, oneshot::Receiver<icons::Outcome>),
}

pub(super) enum Origin {
    Setup,
    Settings,
}

#[derive(Default)]
pub(super) struct Plan {
    drafts: Vec<Greeting>,
    include_icons: Option<bool>,
    pub editing_review: bool,
}

impl Plan {
    pub fn draft(&self, kind: Kind) -> Option<&Greeting> {
        self.drafts.iter().find(|g| g.kind == kind)
    }

    pub fn progress(&self, kind: Kind) -> String {
        if self.editing_review {
            return tr("Edit greeting", "Modifica messaggio").into();
        }
        let n = if kind == Kind::Goodbye {
            self.drafts.len()
        } else {
            1
        };
        format!("{} {n}/{}", tr("Greeting", "Messaggio"), self.drafts.len())
    }

    pub fn next(&self, kind: Kind) -> &'static str {
        if self.editing_review {
            tr("Review changes →", "Torna al riepilogo →")
        } else if self.drafts.len() == 2 && kind == Kind::Welcome {
            tr("Next: Goodbye →", "Avanti: arrivederci →")
        } else {
            tr("Continue →", "Continua →")
        }
    }

    pub fn replace(&mut self, draft: Greeting) {
        if let Some(selected) = self.drafts.iter_mut().find(|g| g.kind == draft.kind) {
            *selected = draft;
        }
    }
}

pub(super) fn cancel() -> Reply {
    ui::note(
        tr("Setup closed", "Configurazione chiusa"),
        tr(
            "Nothing changed for greetings or icons. Open /setup to start again.",
            "Non ho cambiato saluti o icone. Per ricominciare usa /setup.",
        ),
    )
    .update()
    .with_button(ui::button(HELP, tr("Help", "Guida")))
}

fn finish(summary: &str, result: &str, icons: &Icons, picture: Option<&str>) -> Result<Reply> {
    let card = Card::new()
        .title(tr("You're all set.", "Configurazione completata"))
        .text(icons.text(Icon::Check, summary))
        .field(tr("Server icons", "Icone del server"), result);
    Ok(ui::private(ui::illustrated(card, picture)?)
        .update()
        .with_button(ui::button(
            SETUP,
            tr("Back to setup", "Torna alla configurazione"),
        ))
        .with_button(ui::button(OPEN, tr("Server settings", "Impostazioni")))
        .with_button(ui::button(HELP, tr("Help", "Guida"))))
}

impl Panel {
    pub(super) async fn show_step(
        &self,
        ctx: &Context,
        owner: Owner,
        channel: &MatadorId,
        step: Step,
        reply: Reply,
    ) -> Result<Reply> {
        let disposable = matches!(
            step,
            Step::Start | Step::First(_) | Step::Choose(_) | Step::Icons(_)
        );
        self.remember(
            owner,
            channel,
            ctx.interaction_id(),
            Screen::Setup(step),
            None,
        )
        .await;
        Ok(if disposable {
            self.settings.navigation.show(ctx, reply)
        } else if ctx.kind() == Some(InteractionKind::Chat) {
            reply
        } else {
            reply.update()
        })
    }

    pub(super) async fn choose(
        &self,
        ctx: &Context,
        owner: Owner,
        channel: &MatadorId,
        plan: Plan,
    ) -> Result<Reply> {
        let id = ctx.interaction_id();
        let icons = self.icons_for(&owner.0);
        let Ok((welcome, goodbye)) = self.saved_greetings(&owner.0).await else {
            return Ok(unavailable());
        };
        let intro = tr(
            "I can welcome new members, say goodbye when someone leaves, or do both. You'll choose the channels next.",
            "Vuoi accogliere chi entra, salutare chi se ne va o fare entrambe le cose? Puoi scegliere un canale diverso per ogni messaggio.",
        );
        let card = Card::new()
            .title(tr(
                "Which greetings would you like?",
                "Quali messaggi vuoi impostare?",
            ))
            .text(icons.text(Icon::Home, intro));
        let mut status = Card::new()
            .title(tr("Current settings", "Impostazioni attuali"))
            .footer(tr(
                "Unselected greetings stay as they are.",
                "I messaggi che non selezioni restano invariati.",
            ));
        for (kind, icon, saved) in [
            (Kind::Welcome, Icon::Happy, welcome),
            (Kind::Goodbye, Icon::Wink, goodbye),
        ] {
            let destination =
                |g: &Greeting| channels::label(&self.settings, &owner.0, channel, &g.channel);
            let line = match saved {
                Some(g) if g.enabled => {
                    format!("{} / {}", tr("Live", "Attivo"), destination(&g))
                }
                Some(g) => format!("{} / {}", tr("Paused", "In pausa"), destination(&g)),
                None => tr("Off", "Non configurato").into(),
            };
            status = status.field(kind.event(), icons.text(icon, &line));
        }
        let mut reply =
            ui::private(ui::illustrated(card, self.settings.setup.as_deref())?).with_card(status);
        for kind in [Kind::Welcome, Kind::Goodbye] {
            reply = reply.with_button(Button::action(control(kind.key(), id)?, kind.label())?);
        }
        reply = reply.with_button(Button::action(
            control("both", id)?,
            tr("Both", "Entrambi"),
        )?);
        reply = reply.with_button(ui::button(
            SETUP,
            if plan.drafts.is_empty() {
                tr("← Setup", "← Configurazione")
            } else {
                tr("Discard drafts", "Scarta bozze")
            },
        ));
        self.show_step(ctx, owner, channel, Step::Choose(plan), reply)
            .await
    }

    async fn begin(
        &self,
        ctx: &Context,
        owner: Owner,
        channel: &MatadorId,
        previous: Plan,
        action: &str,
    ) -> Result<Reply> {
        let mut plan = Plan {
            include_icons: previous.include_icons,
            ..Plan::default()
        };
        for kind in [Kind::Welcome, Kind::Goodbye] {
            if action != "both" && action != kind.key() {
                continue;
            }
            let draft = match previous.draft(kind) {
                Some(g) => g.clone(),
                None => match self.store.read(&owner.0, kind).await {
                    Ok(saved) => saved.unwrap_or_else(|| kind.preset(channel)),
                    Err(_) => return Ok(unavailable()),
                },
            };
            plan.drafts.push(draft);
        }
        self.destination(ctx, owner, channel, plan.drafts[0].clone(), plan)
            .await
    }

    pub(super) async fn destination(
        &self,
        ctx: &Context,
        owner: Owner,
        channel: &MatadorId,
        draft: Greeting,
        plan: Plan,
    ) -> Result<Reply> {
        let (screen, reply) = channels::choose(&self.settings, ctx, draft, 0, Some(&plan))?;
        self.remember(owner, channel, ctx.interaction_id(), screen, Some(plan))
            .await;
        Ok(reply)
    }

    pub(super) async fn previous(
        &self,
        ctx: &Context,
        owner: Owner,
        channel: &MatadorId,
        mut plan: Plan,
        draft: Greeting,
    ) -> Result<Reply> {
        let kind = draft.kind;
        plan.replace(draft);
        if kind == Kind::Goodbye && plan.drafts.len() == 2 {
            return self
                .open_greeting(ctx, owner, channel, "welcome", Some(plan))
                .await;
        }
        self.choose(ctx, owner, channel, plan).await
    }

    pub(super) async fn proceed(
        &self,
        ctx: &Context,
        owner: Owner,
        channel: &MatadorId,
        mut plan: Plan,
        draft: Greeting,
    ) -> Result<Reply> {
        let kind = draft.kind;
        plan.replace(draft);
        if !plan.editing_review && kind == Kind::Welcome && plan.drafts.len() == 2 {
            return self
                .destination(ctx, owner, channel, plan.drafts[1].clone(), plan)
                .await;
        }
        if plan.editing_review
            || plan.include_icons.is_some()
            || self.icons_for(&owner.0).count() == Some(Icon::ALL.len())
        {
            self.review(ctx, owner, channel, plan).await
        } else {
            self.offer_icons(ctx, owner, channel, Step::Interlude(plan))
                .await
        }
    }

    pub(super) async fn review(
        &self,
        ctx: &Context,
        owner: Owner,
        channel: &MatadorId,
        plan: Plan,
    ) -> Result<Reply> {
        let id = ctx.interaction_id();
        let icons = self.icons_for(&owner.0);
        let mut summary = Card::new()
            .title(tr("Ready to turn these on?", "È tutto come vuoi?"))
            .text(tr(
                "Save to enable these messages. Nothing will be posted now.",
                "Conferma per attivare questi messaggi. Non invierò nulla adesso.",
            ));
        let mut previews = Vec::new();
        for g in &plan.drafts {
            let dest = channels::label(&self.settings, &owner.0, channel, &g.channel);
            let line = format!("{dest} / {}", g.style_label(&self.settings));
            summary = summary.field(g.kind.event(), icons.text(Icon::Channel, &line));
            previews.push(match g.render(&self.settings, &owner.0, &owner.1)? {
                Rendered::Card(card) => card,
                Rendered::Text(body) => Card::new().text(body).footer(tr(
                    "Sent as plain text",
                    "Verrà inviato come testo semplice",
                )),
            });
        }
        let (label, status) = if plan.include_icons == Some(true) {
            (
                tr("Save & add icons", "Salva e aggiungi icone"),
                format!(
                    "{} {} emoji.",
                    tr("Add up to", "Aggiungi fino a"),
                    Icon::ALL.len() - icons.count().unwrap_or_default()
                ),
            )
        } else {
            (
                tr("✓ Save greetings", "✓ Salva e attiva"),
                tr("No changes.", "Nessuna modifica.").to_owned(),
            )
        };
        let summary = ui::illustrated(
            summary.field(tr("Server icons", "Icone"), status),
            self.settings.setup.as_deref(),
        )?;
        let mut reply = ui::private(summary);
        for card in previews {
            reply = reply.with_card(card);
        }
        reply = reply.with_button(Button::main_action(control("apply", id)?, label)?);
        for draft in &plan.drafts {
            let label = match draft.kind {
                Kind::Welcome => tr("Edit Welcome", "Modifica benvenuto"),
                Kind::Goodbye => tr("Edit Goodbye", "Modifica arrivederci"),
            };
            reply = reply.with_button(Button::action(control(draft.kind.key(), id)?, label)?);
        }
        if plan.include_icons.is_some() {
            reply = reply.with_button(Button::action(
                control("icons", id)?,
                tr("Change icons", "Cambia icone"),
            )?);
        }
        reply = reply.with_button(Button::action(
            control("back", id)?,
            tr("Change selection", "Cambia selezione"),
        )?);
        reply = reply.with_button(Button::action(
            control("cancel", id)?,
            tr("Cancel", "Annulla"),
        )?);
        self.show_step(ctx, owner, channel, Step::Review(plan), reply)
            .await
    }

    pub(super) async fn advance(
        &self,
        ctx: &Context,
        owner: Owner,
        channel: &MatadorId,
        step: Step,
        action: &str,
    ) -> Result<Reply> {
        match (step, action) {
            (Step::First(state), _) => self.first_action(ctx, owner, channel, state, action).await,
            (Step::Start, "guide") => self.resume(ctx, owner, channel).await,
            (Step::Start, "greetings") => self.choose(ctx, owner, channel, Plan::default()).await,
            (Step::Start, "language") => {
                self.pick_language(ctx, owner, channel, Origin::Setup).await
            }
            (Step::Choose(_) | Step::Review(..) | Step::Interlude(_), "cancel") => Ok(cancel()),
            (Step::Choose(plan), "welcome" | "goodbye" | "both") => {
                self.begin(ctx, owner, channel, plan, action).await
            }
            (Step::Review(mut plan), "welcome" | "goodbye")
                if plan.drafts.iter().any(|g| g.kind.key() == action) =>
            {
                plan.editing_review = true;
                self.open_greeting(ctx, owner, channel, action, Some(plan))
                    .await
            }
            (Step::Interlude(mut plan), "include" | "later") => {
                plan.include_icons = Some(action == "include");
                self.review(ctx, owner, channel, plan).await
            }
            (Step::Interlude(plan), "back") if plan.include_icons.is_some() => {
                self.review(ctx, owner, channel, plan).await
            }
            (Step::Interlude(plan), "back") => {
                let action = plan
                    .drafts
                    .last()
                    .expect("at least one greeting")
                    .kind
                    .key();
                self.open_greeting(ctx, owner, channel, action, Some(plan))
                    .await
            }
            (Step::Review(plan), "back") => self.choose(ctx, owner, channel, plan).await,
            (Step::Review(plan), "icons") if plan.include_icons.is_some() => {
                self.offer_icons(ctx, owner, channel, Step::Interlude(plan))
                    .await
            }
            (Step::Review(mut plan), "apply") => {
                let mut lines = Vec::new();
                for g in &mut plan.drafts {
                    if !channels::available(&self.settings, &owner.0, channel, &g.channel) {
                        return Ok(channels::missing());
                    }
                    g.enabled = true;
                    lines.push(format!(
                        "{} → {}",
                        g.kind.event(),
                        channels::label(&self.settings, &owner.0, channel, &g.channel)
                    ));
                }
                match self.store.save_all(&owner.0, &plan.drafts).await {
                    Ok(true) if plan.include_icons == Some(true) => {
                        self.install_icons(ctx, owner, channel, lines.join("\n"))
                            .await
                    }
                    Ok(true) => finish(
                        &lines.join("\n"),
                        tr("No icons added.", "Non ho aggiunto icone."),
                        &self.icons_for(&owner.0),
                        self.settings.home.as_deref(),
                    ),
                    Ok(false) => Ok(expired()),
                    Err(_) => Ok(unavailable()),
                }
            }
            (Step::Start, "icons") => {
                self.offer_icons(ctx, owner, channel, Step::Icons(Origin::Setup))
                    .await
            }
            (Step::Icons(Origin::Setup), "back") => self.start(ctx, owner, channel).await,
            (Step::Icons(Origin::Settings), "back") => self.home(ctx, owner, channel, true).await,
            (Step::Icons(_), "install") => {
                self.install_icons(
                    ctx,
                    owner,
                    channel,
                    tr("Greetings unchanged.", "Saluti invariati.").into(),
                )
                .await
            }
            (Step::Working(summary, mut result), "check") => match result.try_recv() {
                Err(oneshot::error::TryRecvError::Empty) => {
                    self.progress(ctx, owner, channel, summary, result).await
                }
                outcome => report(
                    &summary,
                    outcome,
                    &self.icons_for(&owner.0),
                    self.settings.home.as_deref(),
                ),
            },
            _ => Ok(expired()),
        }
    }

    pub(super) async fn offer_icons(
        &self,
        ctx: &Context,
        owner: Owner,
        channel: &MatadorId,
        step: Step,
    ) -> Result<Reply> {
        let id = ctx.interaction_id();
        let icons = self.icons_for(&owner.0);
        let full = icons.count() == Some(Icon::ALL.len());
        let interlude = matches!(step, Step::Interlude(_));
        let text = if full {
            tr(
                "All icons are ready. You'll see them in /help and /config.",
                "Tutte le icone sono disponibili. Le trovi in /help e /config.",
            )
        } else {
            tr(
                "Add Quesadilla's icons and expressions to this server?",
                "Vuoi aggiungere le icone e le faccine di Quesadilla al server?",
            )
        };
        let mut card = Card::new()
            .title(tr("Make yourself at home.", "Fai come a casa tua."))
            .text(icons.text(Icon::Happy, text));
        if let Some(count) = icons.count() {
            card = card.field(
                tr("Icons", "Icone"),
                format!(
                    "{count}/{} {}",
                    Icon::ALL.len(),
                    tr("available", "disponibili")
                ),
            );
        }
        if !full {
            card = card.footer(crate::app::permissions::emoji_help());
        }
        let mut pack = Card::new()
            .title(format!(
                "{} {}",
                Icon::ALL.len(),
                tr("server emoji", "emoji per il server")
            ))
            .text(tr(
                "I use these in /help and /config. You can use them in chat, too.",
                "Le uso in /help e /config. Puoi usarle anche tu in chat.",
            ));
        if self.settings.icons.is_none() {
            pack = pack.field(
                tr("In the pack", "Nella raccolta"),
                Icon::ALL
                    .iter()
                    .map(|i| i.name())
                    .collect::<Vec<_>>()
                    .join(", "),
            );
        }
        if interlude {
            pack = pack.footer(tr(
                "Either choice takes you to review. Nothing installs yet.",
                "Potrai cambiare idea nel riepilogo prima di salvare.",
            ));
        } else if !full {
            pack = pack.footer(tr(
                "I'll skip names already in use.",
                "Salterò i nomi già in uso.",
            ));
        }
        let mut reply = ui::private(ui::illustrated(card, self.settings.tea.as_deref())?)
            .with_card(ui::illustrated(pack, self.settings.icons.as_deref())?);
        if interlude {
            reply = reply
                .with_button(Button::main_action(
                    control("include", id)?,
                    tr("Include icons", "Sì, aggiungile"),
                )?)
                .with_button(Button::action(
                    control("later", id)?,
                    tr("Maybe later", "Non ora"),
                )?);
        } else if !full {
            reply = reply.with_button(Button::main_action(
                control("install", id)?,
                tr("Install icons", "Installa icone"),
            )?);
        }
        reply = reply.with_button(Button::action(
            control("back", id)?,
            tr("Back", "Indietro"),
        )?);
        self.show_step(ctx, owner, channel, step, reply).await
    }

    async fn install_icons(
        &self,
        ctx: &Context,
        owner: Owner,
        channel: &MatadorId,
        summary: String,
    ) -> Result<Reply> {
        let Ok(mut result) = self.icons.start(ctx.ids().clone()) else {
            return Ok(ui::private(
                Card::new()
                    .title(tr(
                        "Other icons are still uploading",
                        "Sto caricando altre icone",
                    ))
                    .text(tr(
                        "Try Server icons in /config in a moment.",
                        "Riprova tra poco da /config > Icone.",
                    ))
                    .field(tr("Greetings", "Saluti"), summary),
            )
            .with_button(ui::button(OPEN, tr("Server settings", "Impostazioni")))
            .update());
        };
        match timeout(Duration::from_millis(850), &mut result).await {
            Ok(outcome) => report(
                &summary,
                outcome,
                &self.icons_for(&owner.0),
                self.settings.home.as_deref(),
            ),
            Err(_) => self.progress(ctx, owner, channel, summary, result).await,
        }
    }

    async fn progress(
        &self,
        ctx: &Context,
        owner: Owner,
        channel: &MatadorId,
        summary: String,
        result: oneshot::Receiver<icons::Outcome>,
    ) -> Result<Reply> {
        let reply = ui::private(
            Card::new()
                .title(tr("Adding your icons", "Sto aggiungendo le icone"))
                .text(tr(
                    "Check progress in a few seconds. This won't restart the upload.",
                    "Controlla tra qualche secondo. Il caricamento non ripartirà da capo.",
                ))
                .field(tr("Greetings", "Saluti"), &summary),
        )
        .with_button(Button::action(
            control("check", ctx.interaction_id())?,
            tr("Check progress", "Controlla stato"),
        )?);
        self.show_step(ctx, owner, channel, Step::Working(summary, result), reply)
            .await
    }
}

fn report<E>(
    summary: &str,
    outcome: std::result::Result<icons::Outcome, E>,
    icons: &Icons,
    picture: Option<&str>,
) -> Result<Reply> {
    let outcome = outcome.unwrap_or(icons::Outcome::Interrupted);
    if let icons::Outcome::Complete { added, skipped } = outcome {
        let status = match (added, skipped) {
            (0, _) => tr(
                "No new icons added. I skipped existing names and previous installs.",
                "Nessuna nuova icona. Ho saltato i nomi in uso e le installazioni precedenti.",
            )
            .to_owned(),
            (_, 0) => format!(
                "{} {added}. {}",
                tr("Icons added:", "Icone aggiunte:"),
                tr(
                    "Search for q_ in the emoji picker.",
                    "Cerca q_ nel menu delle emoji."
                )
            ),
            _ => format!(
                "{} {added}. {} {skipped}.",
                tr("Added:", "Aggiunte:"),
                tr("Skipped:", "Saltate:")
            ),
        };
        return finish(summary, &status, icons, picture);
    }
    let mut reply = ui::private(
        Card::new()
            .title(tr("Icon setup paused", "Installazione delle icone sospesa"))
            .text(outcome.message())
            .field(tr("Greetings", "Saluti"), summary),
    );
    if !matches!(outcome, icons::Outcome::Unconfirmed) {
        reply = reply.with_button(ui::primary(
            "setup-icons",
            tr("Review icons", "Rivedi icone"),
        ));
    }
    Ok(reply
        .with_button(ui::button(
            "utility-bot",
            tr("Bot permissions", "Permessi del bot"),
        ))
        .with_button(ui::button(SETUP, tr("Continue", "Continua")))
        .update())
}
