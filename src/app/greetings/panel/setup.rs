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
use crate::app::ui;

pub(super) enum Step {
    Choose(Vec<Greeting>),
    Interlude(Plan),
    Review(Plan, bool),
    Icons(Origin),
    Working(String, oneshot::Receiver<icons::Outcome>),
}

pub(super) enum Origin {
    Setup(Vec<Greeting>),
    Settings,
}

pub(super) struct Plan {
    drafts: Vec<Greeting>,
    index: usize,
    pub customizing: bool,
}

impl Plan {
    pub fn progress(&self) -> String {
        format!("Greeting {} of {}", self.index + 1, self.drafts.len())
    }

    pub fn next_label(&self) -> &'static str {
        if self.index + 1 < self.drafts.len() {
            "Next: Goodbye"
        } else {
            "Continue"
        }
    }
}

pub(super) fn cancel() -> Reply {
    ui::note(
        "Setup closed",
        "Nothing changed. Come back anytime with /setup.",
    )
    .update()
    .with_button(ui::button(HELP, "Help"))
}

fn finish(summary: &str, result: &str, icons: &Icons) -> Reply {
    let card = Card::new()
        .title("You're all set.")
        .text(icons.text(Icon::Check, summary))
        .field("Server icons", result);
    ui::private(card)
        .update()
        .with_button(ui::button(OPEN, "Server settings"))
        .with_button(ui::button(HELP, "Help"))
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
        let icons = self.icons_for(&owner.0);
        let card = Card::new()
            .title("Who should I greet?")
            .text(icons.text(
                Icon::Home,
                "Pick a greeting, choose its channel, then review it before it goes live.",
            ))
            .field(
                "Welcome",
                icons.text(Icon::Happy, "Say hello when someone joins."),
            )
            .field(
                "Goodbye",
                icons.text(Icon::Wink, "Say goodbye when someone leaves."),
            )
            .footer("Other greetings stay as they are. Drafts expire after 5 minutes.");
        let reply = ui::private(card)
            .with_button(Button::main_action(control("welcome", id)?, "Welcome")?)
            .with_button(Button::action(control("goodbye", id)?, "Goodbye")?)
            .with_button(Button::action(control("both", id)?, "Both")?)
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
        plan.customizing = false;
        if action == "home" {
            if plan.index == 0 {
                return self.choose(ctx, owner, channel, plan.drafts).await;
            }
            plan.index -= 1;
        } else if plan.index + 1 < plan.drafts.len() {
            plan.index += 1;
        } else {
            if self.icons_for(&owner.0).count() == Some(Icon::ALL.len()) {
                return self.review(ctx, owner, channel, plan, false).await;
            }
            return self
                .offer_icons(ctx, owner, channel, Step::Interlude(plan))
                .await;
        }
        self.show_draft(ctx, owner, channel, plan).await
    }

    async fn review(
        &self,
        ctx: &Context,
        owner: Owner,
        channel: &MatadorId,
        plan: Plan,
        install: bool,
    ) -> Result<Reply> {
        let id = ctx.interaction_id();
        let icons = self.icons_for(&owner.0);
        let mut summary = Card::new()
            .title("Ready to switch on?")
            .text("Saving turns on these greetings. Nothing gets posted now.");
        let mut previews = Vec::new();
        for g in &plan.drafts {
            let dest = channels::label(&self.settings, &owner.0, channel, &g.channel);
            let line = format!("{dest} / {}", g.style_label(&self.settings));
            summary = summary.field(g.kind.label(), icons.text(Icon::Channel, &line));
            previews.push(match g.render(&self.settings, &owner.0, &owner.1)? {
                Rendered::Card(card) => card,
                Rendered::Text(body) => Card::new().text(body).footer("Sent as plain text"),
            });
        }
        let (label, status) = if install {
            (
                "Save & add icons",
                format!("Add up to {} server emoji.", Icon::ALL.len()),
            )
        } else {
            ("Save greetings", "No changes.".to_owned())
        };
        let mut reply = ui::private(summary.field("Server icons", status));
        for card in previews {
            reply = reply.with_card(card);
        }
        reply = reply
            .with_button(Button::main_action(control("apply", id)?, label)?)
            .with_button(Button::action(control("back", id)?, "Back")?)
            .with_button(Button::action(control("cancel", id)?, "Cancel")?);
        self.show_step(ctx, owner, channel, Step::Review(plan, install), reply)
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
            (Step::Choose(_) | Step::Review(..) | Step::Interlude(_), "cancel") => Ok(cancel()),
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
                self.show_draft(
                    ctx,
                    owner,
                    channel,
                    Plan {
                        drafts,
                        index: 0,
                        customizing: false,
                    },
                )
                .await
            }
            (Step::Interlude(plan), "include" | "later") => {
                self.review(ctx, owner, channel, plan, action == "include")
                    .await
            }
            (Step::Interlude(plan), "back") => self.show_draft(ctx, owner, channel, plan).await,
            (Step::Review(plan, _), "back") => {
                if self.icons_for(&owner.0).count() == Some(Icon::ALL.len()) {
                    self.show_draft(ctx, owner, channel, plan).await
                } else {
                    self.offer_icons(ctx, owner, channel, Step::Interlude(plan))
                        .await
                }
            }
            (Step::Review(mut plan, install), "apply") => {
                let mut lines = Vec::new();
                for g in &mut plan.drafts {
                    if !channels::available(&self.settings, &owner.0, channel, &g.channel) {
                        return Ok(channels::missing());
                    }
                    g.enabled = true;
                    lines.push(format!(
                        "{} enabled in {}",
                        g.kind.label(),
                        channels::label(&self.settings, &owner.0, channel, &g.channel)
                    ));
                }
                match self.store.save_all(&owner.0, &plan.drafts).await {
                    Ok(true) if install => {
                        self.install_icons(ctx, owner, channel, lines.join("\n"))
                            .await
                    }
                    Ok(true) => Ok(finish(
                        &lines.join("\n"),
                        "No changes.",
                        &self.icons_for(&owner.0),
                    )),
                    Ok(false) => Ok(expired()),
                    Err(_) => Ok(unavailable()),
                }
            }
            (Step::Choose(previous), "icons") => {
                self.offer_icons(ctx, owner, channel, Step::Icons(Origin::Setup(previous)))
                    .await
            }
            (Step::Icons(Origin::Setup(drafts)), "back") => {
                self.choose(ctx, owner, channel, drafts).await
            }
            (Step::Icons(Origin::Settings), "back") => self.home(ctx, owner, channel, true).await,
            (Step::Icons(_), "install") => {
                self.install_icons(ctx, owner, channel, "Greetings unchanged.".into())
                    .await
            }
            (Step::Working(summary, mut result), "check") => match result.try_recv() {
                Err(oneshot::error::TryRecvError::Empty) => {
                    self.progress(ctx, owner, channel, summary, result).await
                }
                outcome => Ok(report(&summary, outcome, &self.icons_for(&owner.0))),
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
            "All the icons are here. Look for them in Help and your server settings."
        } else {
            "Quesadilla comes with a small collection of custom icons and expressions.\n\nWould you like to add them to your server?"
        };
        let card = Card::new()
            .title("Make yourself at home.")
            .text(icons.text(Icon::Happy, text));
        let mut pack = Card::new()
            .title(format!("{} server emoji", Icon::ALL.len()))
            .text("I'll use them in Help, settings and replies. You can use them in chat, too.");
        if self.settings.icons.is_none() {
            pack = pack.field(
                "In the pack",
                Icon::ALL
                    .iter()
                    .map(|i| i.name())
                    .collect::<Vec<_>>()
                    .join(", "),
            );
        }
        if interlude {
            pack = pack.footer("Optional. Next, review your choices before saving.");
        } else if !full {
            pack = pack.footer("I'll skip names already in use.");
        }
        let mut reply =
            ui::private(card).with_card(ui::illustrated(pack, self.settings.icons.as_deref())?);
        if interlude {
            reply = reply
                .with_button(Button::main_action(
                    control("include", id)?,
                    "Include icons",
                )?)
                .with_button(Button::action(control("later", id)?, "Maybe later")?);
        } else if !full {
            reply = reply.with_button(Button::main_action(
                control("install", id)?,
                "Install icons",
            )?);
        }
        reply = reply.with_button(Button::action(control("back", id)?, "Back")?);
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
                    .title("The icon queue is busy")
                    .text("Try Server icons in /config in a moment.")
                    .field("Greetings", summary),
            )
            .with_button(ui::button(OPEN, "Server settings"))
            .update());
        };
        match timeout(Duration::from_millis(850), &mut result).await {
            Ok(outcome) => Ok(report(&summary, outcome, &self.icons_for(&owner.0))),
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
                .title("Adding your icons")
                .text("This can take a few seconds. Check here without starting over.")
                .field("Greetings", &summary),
        )
        .with_button(Button::action(
            control("check", ctx.interaction_id())?,
            "Check progress",
        )?);
        self.show_step(ctx, owner, channel, Step::Working(summary, result), reply)
            .await
    }
}

fn report<E>(
    summary: &str,
    outcome: std::result::Result<icons::Outcome, E>,
    icons: &Icons,
) -> Reply {
    let outcome = outcome.unwrap_or(icons::Outcome::Interrupted);
    if let icons::Outcome::Complete { added, skipped } = outcome {
        let status = match (added, skipped) {
            (0, _) => {
                "No new icons added. I skipped existing names and previous installs.".to_owned()
            }
            (_, 0) => format!("All {added} added. Look for q_ in the emoji picker."),
            _ => format!("{added} added. I skipped {skipped} existing names or previous installs."),
        };
        return finish(summary, &status, icons);
    }
    ui::private(
        Card::new()
            .title("Icon setup paused")
            .text(outcome.message())
            .field("Greetings", summary),
    )
    .with_button(ui::button(OPEN, "Server settings"))
    .with_button(ui::button(HELP, "Help"))
    .update()
}
