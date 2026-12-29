use torero::components::{Button, Card, ComponentId, Form, FormField};
use torero::events::InteractionKind;
use torero::ids::MatadorId;
use torero::{Context, Reply, Result};

use super::{Greeting, OPEN, Plan, ServerSettings, channels, expired};
use crate::app::commands::HELP;
use crate::app::icon::{Icon, Icons};
use crate::app::ui;

pub(super) fn control(action: &str, id: &MatadorId) -> Result<ComponentId> {
    ComponentId::parse(&format!("cfg:{action}:{id}"))
}

pub(super) fn home(
    id: &MatadorId,
    welcome: Option<&Greeting>,
    goodbye: Option<&Greeting>,
    icons: &Icons,
    destination: impl Fn(&MatadorId) -> String,
) -> Result<Reply> {
    let status = |value: Option<&Greeting>| match value {
        Some(g) if !g.enabled => format!("Paused in {}", destination(&g.channel)),
        Some(g) => format!("On in {}", destination(&g.channel)),
        None => "Off".to_owned(),
    };
    let card = Card::new()
        .title("Server greetings")
        .text(icons.text(Icon::Settings, "Choose a greeting to edit or pause it."))
        .field("Welcome", icons.text(Icon::Happy, &status(welcome)))
        .field("Goodbye", icons.text(Icon::Wink, &status(goodbye)));
    let info = match icons.count() {
        Some(0) => "Add Quesadilla's icons to chat and bot replies.".to_owned(),
        Some(n) => format!("{n} of {} available in this server.", Icon::ALL.len()),
        None => "I can't see this server's emoji list right now.".to_owned(),
    };
    Ok(ui::private(card)
        .with_card(
            Card::new()
                .title("Server icons")
                .text(icons.text(Icon::Info, &info)),
        )
        .with_button(Button::action(control("welcome", id)?, "Welcome")?)
        .with_button(Button::action(control("goodbye", id)?, "Goodbye")?)
        .with_button(Button::action(control("icons", id)?, "Server icons")?)
        .with_button(ui::button(HELP, "Help")))
}

pub(super) fn preview(
    settings: &ServerSettings,
    ctx: &Context,
    g: &Greeting,
    error: Option<&str>,
    plan: Option<&Plan>,
) -> Result<Reply> {
    let ids = ctx.ids();
    let (Some(server), Some(person), Some(channel)) =
        (&ids.server_id, &ids.person_id, &ids.channel_id)
    else {
        return Ok(expired());
    };
    let id = ctx.interaction_id();
    let destination = channels::label(settings, server, channel, &g.channel);
    let icons = Icons::lookup(Some(&settings.admins.directory), Some(server));
    let heading = match plan {
        Some(plan) if plan.customizing => format!("Customize {}", g.kind.label()),
        Some(plan) => format!("{} / {}", plan.progress(), g.kind.label()),
        None => format!("{} preview", g.kind.label()),
    };
    let mut caption = format!(
        "{}\n{}",
        icons.text(Icon::Edit, &heading),
        icons.text(
            Icon::Channel,
            &format!("{} / {}", destination, g.style_label(settings))
        )
    );
    let save = if g.enabled {
        "Save changes"
    } else if g.channel != *channel {
        "Enable"
    } else {
        "Enable here"
    };
    if let Some(error) = error {
        caption.push_str(&format!("\n{error} Your previous draft is shown below."));
    }
    let mut reply = g.render(settings, server, person)?.preview(caption);
    if let Some(wizard) = plan
        && error.is_none()
    {
        reply = if wizard.customizing {
            reply
                .with_button(Button::main_action(control("done", id)?, "Done editing")?)
                .with_button(Button::action(control("edit", id)?, "Edit text")?)
                .with_button(Button::action(control("image", id)?, "Image")?)
                .with_button(Button::action(control("style", id)?, "Next style")?)
        } else {
            reply
                .with_button(Button::main_action(
                    control("forward", id)?,
                    wizard.next_label(),
                )?)
                .with_button(Button::action(control("channels", id)?, "Channel")?)
                .with_button(Button::action(control("customize", id)?, "Customize")?)
                .with_button(Button::action(control("home", id)?, "Back")?)
                .with_button(Button::action(control("cancel", id)?, "Cancel")?)
        };
        return Ok(if ctx.kind() == Some(InteractionKind::Form) {
            reply
        } else {
            reply.update()
        });
    }
    if error.is_none() {
        reply = reply.with_button(Button::main_action(control("save", id)?, save)?);
    }
    reply = reply.with_button(Button::action(control("edit", id)?, "Edit text")?);
    reply = reply.with_button(Button::action(control("image", id)?, "Image")?);
    if error.is_none() {
        reply = reply.with_button(Button::action(control("channels", id)?, "Channel")?);
        if g.channel != *channel && g.enabled {
            reply = reply.with_button(Button::action(control("here", id)?, "Move here")?);
        }
        reply = reply.with_button(Button::action(control("style", id)?, "Next style")?);
        if g.enabled {
            reply = reply.with_button(Button::action(control("pause", id)?, "Pause")?);
        }
    }
    reply = reply.with_button(Button::action(control("home", id)?, "Back")?);
    if plan.is_some() {
        reply = reply.with_button(Button::action(control("cancel", id)?, "Cancel")?);
    }
    Ok(if ctx.kind() != Some(InteractionKind::Form) {
        reply.update()
    } else {
        reply
    })
}

pub(super) fn editor(id: &MatadorId) -> Result<Reply> {
    let form = Form::new(
        control("submit", id)?,
        "Edit greeting",
        vec![
            FormField::new(
                ComponentId::parse("title")?,
                "Title (1-80 characters)",
                false,
            )?,
            FormField::new(
                ComponentId::parse("body")?,
                "Message (1-800). IDs: {user_id}, {server_id}",
                true,
            )?,
        ],
    )?;
    Ok(Reply::default().with_form(form))
}

pub(super) fn pause(id: &MatadorId, kind: super::Kind) -> Result<Reply> {
    let title = format!("Pause {}?", kind.label());
    let message =
        "I'll stop sending this greeting. Your saved settings stay, but you'll lose unsaved edits.";
    Ok(ui::note(&title, message)
        .update()
        .with_button(Button::main_action(
            control("confirm", id)?,
            "Confirm pause",
        )?)
        .with_button(Button::action(control("back", id)?, "Keep editing")?))
}

pub(super) fn saved(greeting: &Greeting, destination: &str, icons: &Icons) -> Reply {
    let (status, message) = match (greeting.enabled, greeting.kind) {
        (true, super::Kind::Welcome) => ("is on", "I'll greet new members when they join."),
        (true, super::Kind::Goodbye) => ("is on", "I'll post a goodbye when someone leaves."),
        (false, _) => (
            "is paused",
            "Your text is saved. You can turn it back on anytime.",
        ),
    };
    let title = if greeting.enabled {
        format!("{} {status} in {destination}", greeting.kind.label())
    } else {
        format!("{} {status}", greeting.kind.label())
    };
    ui::note(&title, &icons.text(Icon::Check, message))
        .with_button(ui::button(OPEN, "Server settings"))
        .update()
}
