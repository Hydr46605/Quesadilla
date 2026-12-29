use std::time::Duration;

use tokio::sync::oneshot;
use tokio::time::timeout;
use torero::components::{Button, Card};
use torero::events::InteractionKind;
use torero::ids::MatadorId;
use torero::{Context, Reply, Result};

use super::view::control;
use super::{Greeting, Kind, OPEN, Owner, Panel, Screen, channels, expired, icons, unavailable};
use crate::app::ui;

pub(super) enum Step {
    Choose(Vec<Greeting>),
    Review(Plan),
    Icons(String),
    Working(String, oneshot::Receiver<icons::Outcome>),
}

pub(super) struct Plan {
    drafts: Vec<Greeting>,
    index: usize,
}

impl Plan {
    pub fn progress(&self) -> String {
        format!("Greeting {} of {}", self.index + 1, self.drafts.len())
    }

    pub fn next_label(&self) -> &'static str {
        if self.index + 1 < self.drafts.len() {
            "Next: Goodbye"
        } else {
            "Review"
        }
    }
}

pub(super) fn cancel() -> Reply {
    ui::note(
        "Setup closed",
        "Nothing changed. Come back anytime with /setup.",
    )
    .update()
}

fn finish(summary: &str, icons: &str) -> Reply {
    let card = Card::new()
        .title("You're all set.")
        .text("You can change your greetings anytime with /config.")
        .field("Greetings", summary)
        .field("Server icons", icons);
    ui::private(card)
        .update()
        .with_button(ui::button(OPEN, "Server settings"))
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
        drafts: Vec<Greeting>,
    ) -> Result<Reply> {
        let id = ctx.interaction_id();
        let card = Card::new()
            .title("Let's set up your server.")
            .text("Which greetings should we set up? I'll leave the rest as they are.")
            .field("Welcome", "Say hello when someone joins.")
            .field("Goodbye", "Leave a note when someone goes.")
            .footer("Preview first, then save. Icons are optional. Drafts expire after 5 minutes.");
        let reply = ui::private(ui::illustrated(card, self.settings.welcome.as_deref())?)
            .with_button(Button::main_action(control("both", id)?, "Both")?)
            .with_button(Button::action(control("welcome", id)?, "Welcome")?)
            .with_button(Button::action(control("goodbye", id)?, "Goodbye")?)
            .with_button(Button::action(control("icons", id)?, "Icons only")?)
            .with_button(Button::action(control("cancel", id)?, "Cancel")?);
        self.show_step(ctx, owner, channel, Step::Choose(drafts), reply)
            .await
    }

    async fn show_draft(
        &self,
        ctx: &Context,
        owner: Owner,
        channel: &MatadorId,
        plan: Plan,
    ) -> Result<Reply> {
        let draft = plan.drafts[plan.index].clone();
        let (screen, reply) = self.preview(ctx, draft, None, Some(&plan))?;
        self.remember(owner, channel, ctx.interaction_id(), screen, Some(plan))
            .await;
        Ok(reply)
    }

    pub(super) async fn move_step(
        &self,
        ctx: &Context,
        owner: Owner,
        channel: &MatadorId,
        mut plan: Plan,
        draft: Greeting,
        action: &str,
    ) -> Result<Reply> {
        plan.drafts[plan.index] = draft;
        if action == "home" {
            if plan.index == 0 {
                return self.choose(ctx, owner, channel, plan.drafts).await;
            }
            plan.index -= 1;
        } else if plan.index + 1 < plan.drafts.len() {
            plan.index += 1;
        } else {
            let id = ctx.interaction_id();
            let mut card = Card::new()
                .title("Does this look right?")
                .text("Saving turns on the greetings below. Nothing gets posted now.")
                .footer("Next: optional server icons.");
            for g in &plan.drafts {
                let dest = channels::label(&self.settings, &owner.0, channel, &g.channel);
                card = card.field(
                    g.kind.label(),
                    format!("{dest} / {}", g.style_label(&self.settings)),
                );
            }
            let reply = ui::private(card)
                .with_button(Button::main_action(
                    control("apply", id)?,
                    "Save greetings",
                )?)
                .with_button(Button::action(control("back", id)?, "Back")?)
                .with_button(Button::action(control("cancel", id)?, "Cancel")?);
            return self
                .show_step(ctx, owner, channel, Step::Review(plan), reply)
                .await;
        }
        self.show_draft(ctx, owner, channel, plan).await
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
            (Step::Choose(_) | Step::Review(_), "cancel") => Ok(cancel()),
            (Step::Choose(previous), "welcome" | "goodbye" | "both") => {
                let mut drafts = Vec::new();
                for kind in [Kind::Welcome, Kind::Goodbye] {
                    if action != "both" && action != kind.key() {
                        continue;
                    }
                    if let Some(draft) = previous.iter().find(|g| g.kind == kind) {
                        drafts.push(draft.clone());
                        continue;
                    }
                    let Ok(saved) = self.store.read(&owner.0, kind).await else {
                        return Ok(unavailable());
                    };
                    drafts.push(saved.unwrap_or_else(|| kind.preset(channel)));
                }
                self.show_draft(ctx, owner, channel, Plan { drafts, index: 0 })
                    .await
            }
            (Step::Review(plan), "back") => self.show_draft(ctx, owner, channel, plan).await,
            (Step::Review(mut plan), "apply") => {
                let mut lines = Vec::new();
                for g in &mut plan.drafts {
                    if !channels::available(&self.settings, &owner.0, channel, &g.channel) {
                        return Ok(channels::missing());
                    }
                    g.enabled = true;
                    lines.push(format!(
                        "{} on in {}",
                        g.kind.label(),
                        channels::label(&self.settings, &owner.0, channel, &g.channel)
                    ));
                }
                match self.store.save_all(&owner.0, &plan.drafts).await {
                    Ok(true) => {
                        self.offer_icons(ctx, owner, channel, lines.join("\n"))
                            .await
                    }
                    Ok(false) => Ok(expired()),
                    Err(_) => Ok(unavailable()),
                }
            }
            (Step::Choose(_), "icons") => {
                self.offer_icons(ctx, owner, channel, String::new()).await
            }
            (Step::Icons(summary), "back") if summary.is_empty() => {
                self.choose(ctx, owner, channel, Vec::new()).await
            }
            (Step::Icons(summary), "later") => Ok(finish(
                &greeting_status(&summary),
                "Skipped. Run /setup to add them later.",
            )),
            (Step::Icons(summary), "install") => {
                let Ok(mut result) = self.icons.start(ctx.ids().clone()) else {
                    return Ok(ui::note(
                        "The icon queue is busy",
                        "Try Icons only in /setup in a moment. Your greetings are unchanged.",
                    )
                    .update());
                };
                let summary = greeting_status(&summary);
                match timeout(Duration::from_millis(1100), &mut result).await {
                    Ok(outcome) => Ok(report(&summary, outcome)),
                    Err(_) => self.progress(ctx, owner, channel, summary, result).await,
                }
            }
            (Step::Working(summary, mut result), "check") => match result.try_recv() {
                Err(oneshot::error::TryRecvError::Empty) => {
                    self.progress(ctx, owner, channel, summary, result).await
                }
                outcome => Ok(report(&summary, outcome)),
            },
            _ => Ok(expired()),
        }
    }

    async fn offer_icons(
        &self,
        ctx: &Context,
        owner: Owner,
        channel: &MatadorId,
        summary: String,
    ) -> Result<Reply> {
        let id = ctx.interaction_id();
        let mut card = Card::new()
            .title("Make yourself at home.")
            .text("Quesadilla comes with a small collection of custom icons and expressions.\n\nWould you like to add them to your server?")
            .field("Up to 4 server emoji", icons::names())
            .footer("I'll skip names already in use.");
        if !summary.is_empty() {
            card = card.field("Greetings saved", &summary);
        }
        let mut reply = ui::private(ui::illustrated(card, self.settings.icons.as_deref())?)
            .with_button(Button::main_action(
                control("install", id)?,
                "Install icons",
            )?)
            .with_button(Button::action(control("later", id)?, "Maybe later")?);
        if summary.is_empty() {
            reply = reply.with_button(Button::action(control("back", id)?, "Back")?);
        }
        self.show_step(ctx, owner, channel, Step::Icons(summary), reply)
            .await
    }

    async fn progress(
        &self,
        ctx: &Context,
        owner: Owner,
        channel: &MatadorId,
        summary: String,
        result: oneshot::Receiver<icons::Outcome>,
    ) -> Result<Reply> {
        let reply = ui::note(
            "Adding your icons",
            "This can take a few seconds. You can check here without starting over.",
        )
        .with_button(Button::action(
            control("check", ctx.interaction_id())?,
            "Check progress",
        )?);
        self.show_step(ctx, owner, channel, Step::Working(summary, result), reply)
            .await
    }
}

fn greeting_status(summary: &str) -> String {
    if summary.is_empty() {
        "Unchanged.".into()
    } else {
        summary.to_owned()
    }
}

fn report<E>(summary: &str, outcome: std::result::Result<icons::Outcome, E>) -> Reply {
    let outcome = outcome.unwrap_or(icons::Outcome::Interrupted);
    if let icons::Outcome::Complete { added, skipped } = outcome {
        let status = match (added, skipped) {
            (0, _) => "No new icons needed. I skipped all four.".to_owned(),
            (_, 0) => "All four added. Look for q_ in the emoji picker.".to_owned(),
            _ => format!("{added} added. I skipped {skipped} existing names or previous installs."),
        };
        return finish(summary, &status);
    }
    ui::private(
        Card::new()
            .title("Icon setup paused")
            .text(outcome.message())
            .field("Greetings", summary),
    )
    .with_button(ui::button(super::SETUP, "Open setup"))
    .update()
}
