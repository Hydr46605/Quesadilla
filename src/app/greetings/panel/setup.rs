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
use crate::app::greetings::template::Rendered;
use crate::app::icon::{Icon, Icons};
use crate::app::language::tr;
use crate::app::ui;

pub(super) enum Step {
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
}

impl Plan {
    pub fn draft(&self, kind: Kind) -> Option<&Greeting> {
        self.drafts.iter().find(|g| g.kind == kind)
    }

    pub fn update(&mut self, draft: Greeting, keep: bool) {
        self.drafts.retain(|g| g.kind != draft.kind);
        if keep {
            self.drafts.push(draft);
            self.drafts.sort_by_key(|g| g.kind == Kind::Goodbye);
        }
        if self.drafts.is_empty() {
            self.include_icons = None;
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
        .title(tr("You're all set.", "Tutto pronto!"))
        .text(icons.text(Icon::Check, summary))
        .field(tr("Server icons", "Icone del server"), result);
    Ok(ui::private(ui::illustrated(card, picture)?)
        .update()
        .with_button(ui::button(OPEN, tr("Server settings", "Impostazioni")))
        .with_button(ui::button(HELP, tr("Help", "Guida"))))
}

impl Panel {
    async fn show_step(
        &self,
        ctx: &Context,
        owner: Owner,
        channel: &MatadorId,
        step: Step,
        reply: Reply,
    ) -> Result<Reply> {
        self.remember(
            owner,
            channel,
            ctx.interaction_id(),
            Screen::Setup(step),
            None,
        )
        .await;
        Ok(if ctx.kind() == Some(InteractionKind::Chat) {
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
        let intro = match plan.drafts.len() {
            0 => tr(
                "Pick a greeting to preview its message and choose where to send it.",
                "Scegli un saluto per vedere il messaggio e decidere in quale canale inviarlo.",
            ),
            1 => tr(
                "One draft ready. Add the other greeting or continue.",
                "Hai una bozza. Puoi preparare anche l'altro saluto o proseguire.",
            ),
            _ => tr(
                "Both drafts are ready. Continue to review them together.",
                "Hai preparato entrambi i saluti. Prosegui per rivederli insieme.",
            ),
        };
        let card = Card::new()
            .title(tr("Set up your greetings", "Prepariamo i saluti"))
            .text(icons.text(Icon::Home, intro));
        let mut status = Card::new()
            .title(tr("Where I'll post", "Dove invierò i messaggi"))
            .footer(tr(
                "Drafts expire after 5 minutes of inactivity.",
                "Le bozze scadono dopo 5 minuti di inattività.",
            ));
        for (kind, icon, saved) in [
            (Kind::Welcome, Icon::Happy, welcome),
            (Kind::Goodbye, Icon::Wink, goodbye),
        ] {
            let destination =
                |g: &Greeting| channels::label(&self.settings, &owner.0, channel, &g.channel);
            let line = match (plan.draft(kind), saved) {
                (Some(g), _) => format!("{} / {}", tr("Draft", "Bozza"), destination(g)),
                (None, Some(g)) if g.enabled => {
                    format!("{} / {}", tr("Live", "Attivo"), destination(&g))
                }
                (None, Some(g)) => format!("{} / {}", tr("Paused", "In pausa"), destination(&g)),
                (None, None) if kind == Kind::Welcome => tr(
                    "Off / When someone joins",
                    "Disattivato / Quando entra qualcuno",
                )
                .into(),
                (None, None) => tr(
                    "Off / When someone leaves",
                    "Disattivato / Quando esce qualcuno",
                )
                .into(),
            };
            status = status.field(kind.label(), icons.text(icon, &line));
        }
        let mut reply =
            ui::private(ui::illustrated(card, self.settings.setup.as_deref())?).with_card(status);
        if !plan.drafts.is_empty() {
            reply = reply.with_button(Button::main_action(
                control("continue", id)?,
                if plan.include_icons.is_none() && icons.count() != Some(Icon::ALL.len()) {
                    tr("Next: icons", "Avanti: icone")
                } else {
                    tr("Review", "Riepilogo")
                },
            )?);
        }
        for kind in [Kind::Welcome, Kind::Goodbye] {
            let label = if plan.draft(kind).is_some() {
                format!("{} {}", tr("Edit", "Modifica"), kind.label())
            } else {
                kind.label().to_owned()
            };
            reply = reply.with_button(Button::action(control(kind.key(), id)?, label)?);
        }
        if plan.drafts.is_empty() && icons.count() != Some(Icon::ALL.len()) {
            reply = reply.with_button(Button::action(
                control("icons", id)?,
                tr("Icons only", "Solo icone"),
            )?);
        }
        if plan.drafts.is_empty() {
            reply = reply.with_button(Button::action(
                control("language", id)?,
                tr("Language", "Lingua"),
            )?);
        }
        reply = reply.with_button(Button::action(
            control("cancel", id)?,
            tr("Cancel", "Annulla"),
        )?);
        self.show_step(ctx, owner, channel, Step::Choose(plan), reply)
            .await
    }

    async fn review(
        &self,
        ctx: &Context,
        owner: Owner,
        channel: &MatadorId,
        plan: Plan,
    ) -> Result<Reply> {
        let id = ctx.interaction_id();
        let icons = self.icons_for(&owner.0);
        let mut summary = Card::new()
            .title(tr("Review your greetings", "Controlla i saluti"))
            .text(tr(
                "Saving enables only these greetings. I won't post them now.",
                "Salvando attivi solo questi saluti. Non invierò nessun messaggio adesso.",
            ));
        let mut previews = Vec::new();
        for g in &plan.drafts {
            let dest = channels::label(&self.settings, &owner.0, channel, &g.channel);
            let line = format!("{dest} / {}", g.style_label(&self.settings));
            summary = summary.field(g.kind.label(), icons.text(Icon::Channel, &line));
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
                tr("Save greetings", "Salva saluti"),
                tr("Keep current icons.", "Mantieni le icone attuali.").to_owned(),
            )
        };
        let mut reply = ui::private(summary.field(tr("Server icons", "Icone del server"), status));
        for card in previews {
            reply = reply.with_card(card);
        }
        reply = reply
            .with_button(Button::main_action(control("apply", id)?, label)?)
            .with_button(Button::action(
                control("back", id)?,
                tr("Edit greetings", "Modifica saluti"),
            )?);
        if plan.include_icons.is_some() {
            reply = reply.with_button(Button::action(
                control("icons", id)?,
                tr("Change icons", "Scelta icone"),
            )?);
        }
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
            (Step::Choose(plan), "language") if plan.drafts.is_empty() => {
                self.pick_language(ctx, owner, channel, Origin::Setup).await
            }
            (Step::Choose(_) | Step::Review(..) | Step::Interlude(_), "cancel") => Ok(cancel()),
            (Step::Choose(plan), "welcome" | "goodbye") => {
                self.open_greeting(ctx, owner, channel, action, Some(plan))
                    .await
            }
            (Step::Choose(plan), "continue") if !plan.drafts.is_empty() => {
                if plan.include_icons.is_some()
                    || self.icons_for(&owner.0).count() == Some(Icon::ALL.len())
                {
                    self.review(ctx, owner, channel, plan).await
                } else {
                    self.offer_icons(ctx, owner, channel, Step::Interlude(plan))
                        .await
                }
            }
            (Step::Interlude(mut plan), "include" | "later") => {
                plan.include_icons = Some(action == "include");
                self.review(ctx, owner, channel, plan).await
            }
            (Step::Interlude(plan), "back") if plan.include_icons.is_some() => {
                self.review(ctx, owner, channel, plan).await
            }
            (Step::Review(plan) | Step::Interlude(plan), "back") => {
                self.choose(ctx, owner, channel, plan).await
            }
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
                        "{} {} {}",
                        g.kind.label(),
                        tr("enabled in", "attivo in"),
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
            (Step::Choose(plan), "icons") if plan.drafts.is_empty() => {
                self.offer_icons(ctx, owner, channel, Step::Icons(Origin::Setup))
                    .await
            }
            (Step::Icons(Origin::Setup), "back") => {
                self.choose(ctx, owner, channel, Plan::default()).await
            }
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
                "All ten icons are ready. You'll see them in /help and /config.",
                "Tutte le icone sono disponibili. Le trovi in /help e /config.",
            )
        } else {
            tr(
                "Quesadilla comes with a small collection of custom icons and expressions.\n\nWould you like to add them to your server?",
                "Ho portato con me qualche icona e un paio di faccine.\n\nTi va di aggiungerle al server?",
            )
        };
        let card = Card::new()
            .title(tr("Make yourself at home.", "Fa' come se fossi a casa."))
            .text(icons.text(Icon::Happy, text));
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
                "Dopo la scelta vedrai il riepilogo. Non installo ancora nulla.",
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
                    tr("Include icons", "Includi icone"),
                )?)
                .with_button(Button::action(
                    control("later", id)?,
                    tr("Maybe later", "Magari dopo"),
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
    Ok(ui::private(
        Card::new()
            .title(tr("Icon setup paused", "Installazione delle icone sospesa"))
            .text(outcome.message())
            .field(tr("Greetings", "Saluti"), summary),
    )
    .with_button(ui::button(OPEN, tr("Server settings", "Impostazioni")))
    .with_button(ui::button(HELP, tr("Help", "Guida")))
    .update())
}
