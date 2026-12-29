use torero::components::{Button, Card, ComponentId, Form, FormField};
use torero::events::InteractionKind;
use torero::ids::MatadorId;
use torero::{Context, Reply, Result};

use super::{Greeting, OPEN, ServerSettings, expired};
use crate::app::ui;

fn control(action: &str, id: &MatadorId) -> Result<ComponentId> {
    ComponentId::parse(&format!("cfg:{action}:{id}"))
}

pub(super) fn home(
    id: &MatadorId,
    channel: &MatadorId,
    welcome: Option<&Greeting>,
    goodbye: Option<&Greeting>,
) -> Result<Reply> {
    let status = |value: Option<&Greeting>| match value {
        Some(g) if !g.enabled => "Paused".to_owned(),
        Some(g) if g.channel == *channel => "On in this channel".to_owned(),
        Some(_) => "On in another channel".to_owned(),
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
) -> Result<Reply> {
    let ids = ctx.ids();
    let (Some(server), Some(person), Some(channel)) =
        (&ids.server_id, &ids.person_id, &ids.channel_id)
    else {
        return Ok(expired());
    };
    let id = ctx.interaction_id();
    let mut caption = format!("{} preview: {}", g.kind.label(), g.style_label(settings));
    let save = if g.enabled && g.channel != *channel {
        caption.push_str(&format!(
            "\nMoving here will stop posts in channel {}.",
            g.channel
        ));
        "Move here"
    } else if g.enabled {
        "Save changes"
    } else {
        "Enable here"
    };
    if let Some(error) = error {
        caption.push_str(&format!("\n{error} Your previous text is shown below."));
    }
    let mut reply = g.render(settings, server, person)?.preview(caption);
    if error.is_none() {
        reply = reply.with_button(Button::main_action(control("save", id)?, save)?);
    }
    reply = reply.with_button(Button::action(control("edit", id)?, "Edit text")?);
    if error.is_none() {
        reply = reply.with_button(Button::action(control("style", id)?, "Next style")?);
        if g.enabled {
            reply = reply.with_button(Button::action(control("pause", id)?, "Pause")?);
        }
    }
    reply = reply.with_button(Button::action(control("home", id)?, "Back")?);
    Ok(if ctx.kind() == Some(InteractionKind::Button) {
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

pub(super) fn pause(id: &MatadorId, greeting: &Greeting) -> Result<Reply> {
    let title = format!("Pause {}?", greeting.kind.label());
    let message = format!(
        "I'll stop posting in channel {}. Your saved text stays, but you'll lose unsaved edits.",
        greeting.channel
    );
    Ok(ui::note(&title, &message)
        .update()
        .with_button(Button::main_action(
            control("confirm", id)?,
            "Confirm pause",
        )?)
        .with_button(Button::action(control("back", id)?, "Keep editing")?))
}

pub(super) fn saved(greeting: &Greeting) -> Reply {
    let (status, message) = match (greeting.enabled, greeting.kind) {
        (true, super::Kind::Welcome) => ("is on", "I'll greet new members here when they join."),
        (true, super::Kind::Goodbye) => ("is on", "I'll post here when someone leaves."),
        (false, _) => (
            "is paused",
            "Your text is saved. You can turn it back on anytime.",
        ),
    };
    ui::note(&format!("{} {status}", greeting.kind.label()), message)
        .with_button(ui::button(OPEN, "Server settings"))
        .update()
}
