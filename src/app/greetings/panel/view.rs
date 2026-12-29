use torero::components::{Button, Card, ComponentId, Form, FormField};
use torero::events::InteractionKind;
use torero::ids::MatadorId;
use torero::{Context, Reply, Result};

use super::{Greeting, OPEN, Plan, ServerSettings, channels, expired};
use crate::app::ui;

pub(super) fn control(action: &str, id: &MatadorId) -> Result<ComponentId> {
    ComponentId::parse(&format!("cfg:{action}:{id}"))
}

pub(super) fn home(
    id: &MatadorId,
    welcome: Option<&Greeting>,
    goodbye: Option<&Greeting>,
    destination: impl Fn(&MatadorId) -> String,
) -> Result<Reply> {
    let status = |value: Option<&Greeting>| match value {
        Some(g) if !g.enabled => format!("Paused in {}", destination(&g.channel)),
        Some(g) => format!("On in {}", destination(&g.channel)),
        None => "Off".to_owned(),
    };
    let card = Card::new()
        .title("Server greetings")
        .text("Pick a greeting to preview it here. Nothing goes live until you confirm.")
        .field("Welcome", status(welcome))
        .field("Goodbye", status(goodbye))
        .footer("Private panel. Expires after 5 minutes.");
    Ok(ui::private(card)
        .with_button(Button::action(control("welcome", id)?, "Welcome")?)
        .with_button(Button::action(control("goodbye", id)?, "Goodbye")?))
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
    let mut caption = format!(
        "{} preview: {}\nDestination: {destination}",
        g.kind.label(),
        g.style_label(settings)
    );
    let save = if g.enabled {
        "Save changes"
    } else if g.channel != *channel {
        "Enable"
    } else {
        "Enable here"
    };
    if let Some(plan) = plan {
        caption = format!("{}  /  {caption}", plan.progress());
    }
    if let Some(error) = error {
        caption.push_str(&format!("\n{error} Your previous draft is shown below."));
    }
    let mut reply = g.render(settings, server, person)?.preview(caption);
    if error.is_none() {
        let (action, label) = match plan {
            Some(plan) => ("forward", plan.next_label()),
            None => ("save", save),
        };
        reply = reply.with_button(Button::main_action(control(action, id)?, label)?);
    }
    reply = reply.with_button(Button::action(control("edit", id)?, "Edit text")?);
    reply = reply.with_button(Button::action(control("image", id)?, "Image")?);
    if error.is_none() {
        reply = reply.with_button(Button::action(control("channels", id)?, "Channel")?);
        if plan.is_none() && g.channel != *channel && g.enabled {
            reply = reply.with_button(Button::action(control("here", id)?, "Move here")?);
        }
        reply = reply.with_button(Button::action(control("style", id)?, "Next style")?);
        if plan.is_none() && g.enabled {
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

pub(super) fn saved(greeting: &Greeting, destination: &str) -> Reply {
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
    ui::note(&title, message)
        .with_button(ui::button(OPEN, "Server settings"))
        .update()
}
