use torero::components::{Button, Card, ComponentId, Form, FormField};
use torero::events::InteractionKind;
use torero::ids::MatadorId;
use torero::{Context, Reply, Result};

use super::{Greeting, OPEN, Plan, ServerSettings, channels, expired};
use crate::app::commands::HELP;
use crate::app::icon::{Icon, Icons};
use crate::app::language::{Language, tr};
use crate::app::ui;

pub(super) fn control(action: &str, id: &MatadorId) -> Result<ComponentId> {
    ComponentId::parse(&format!("cfg:{action}:{id}"))
}

pub(super) fn language(id: &MatadorId, picture: Option<&str>) -> Result<Reply> {
    let title = format!(
        "{} · {}",
        tr("Language", "Lingua"),
        Language::current().name()
    );
    let mut reply = ui::scene(
        &title,
        tr(
            "This changes bot replies for everyone on this server. Saved messages stay as written.",
            "La scelta cambia le risposte del bot per tutto il server. I messaggi salvati restano come li hai scritti.",
        ),
        picture,
    );
    for language in Language::ALL {
        let button = control(language.code(), id)?;
        reply = reply.with_button(if language == Language::current() {
            Button::main_action(button, language.name())?
        } else {
            Button::action(button, language.name())?
        });
    }
    Ok(reply.with_button(Button::action(
        control("back", id)?,
        tr("Back", "Indietro"),
    )?))
}

pub(super) fn home(
    id: &MatadorId,
    picture: Option<&str>,
    welcome: Option<&Greeting>,
    goodbye: Option<&Greeting>,
    icons: &Icons,
    destination: impl Fn(&MatadorId) -> String,
) -> Result<Reply> {
    let status = |value: Option<&Greeting>| match value {
        Some(g) if !g.enabled => {
            format!("{} / {}", tr("Paused", "In pausa"), destination(&g.channel))
        }
        Some(g) => format!("{} / {}", tr("Live", "Attivo"), destination(&g.channel)),
        None => tr("Off", "Disattivato").to_owned(),
    };
    let card = Card::new()
        .title(tr("Server settings", "Impostazioni del server"))
        .text(icons.text(
            Icon::Settings,
            tr(
                "Edit a greeting or open a section below.",
                "Modifica un saluto o scegli una delle sezioni qui sotto.",
            ),
        ))
        .field(
            super::Kind::Welcome.event(),
            icons.text(Icon::Happy, &status(welcome)),
        )
        .field(
            super::Kind::Goodbye.event(),
            icons.text(Icon::Wink, &status(goodbye)),
        );
    let info = match icons.count() {
        Some(0) => tr(
            "Preview the pack before adding emoji to this server.",
            "Guarda le icone prima di aggiungerle al server.",
        )
        .to_owned(),
        Some(n) => format!(
            "{n}/{} {}",
            Icon::ALL.len(),
            tr("available in this server.", "disponibili nel server.")
        ),
        None => tr(
            "I can't read this server's emoji list right now.",
            "Non riesco a leggere le emoji del server.",
        )
        .to_owned(),
    };
    Ok(ui::private(ui::illustrated(card, picture)?)
        .with_card(
            Card::new()
                .title(tr("Server icons", "Icone del server"))
                .text(icons.text(Icon::Info, &info)),
        )
        .with_button(Button::action(
            control("welcome", id)?,
            super::Kind::Welcome.label(),
        )?)
        .with_button(Button::action(
            control("goodbye", id)?,
            super::Kind::Goodbye.label(),
        )?)
        .with_button(Button::action(
            control("icons", id)?,
            tr("Server icons", "Icone"),
        )?)
        .with_button(Button::action(
            control("language", id)?,
            tr("Language", "Lingua"),
        )?)
        .with_button(ui::button("roles:settings", tr("Roles", "Ruoli")))
        .with_button(ui::button(
            "roles:panel",
            tr("Role panels", "Pannelli ruoli"),
        ))
        .with_button(ui::button(
            "verify:settings",
            tr("Verification", "Verifica"),
        ))
        .with_button(ui::button(
            "guard:routes:0",
            tr("Log channels", "Canali di log"),
        ))
        .with_button(ui::button("moderate", tr("Moderation", "Moderazione")))
        .with_button(ui::button("desk:settings", tr("Ticket", "Ticket")))
        .with_button(ui::button(
            "posts",
            tr("Recurring posts", "Post ricorrenti"),
        ))
        .with_button(ui::button(
            "updates",
            tr("Bot updates", "Aggiornamenti bot"),
        ))
        .with_button(ui::button("desk:faq", "FAQ"))
        .with_button(ui::button("guard", tr("Security", "Sicurezza")))
        .with_button(ui::button(
            "layout",
            tr("Templates & backups", "Modelli e backup"),
        ))
        .with_button(ui::button(super::SETUP, tr("Setup", "Configurazione")))
        .with_button(ui::button(HELP, tr("Help", "Guida"))))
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
        Some(wizard) => format!("{} · {}", wizard.progress(g.kind), g.kind.event()),
        None => format!("{}: {}", tr("Preview", "Anteprima"), g.kind.label()),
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
        tr("Save changes", "Salva modifiche")
    } else if g.channel != *channel {
        tr("Enable", "Attiva")
    } else {
        tr("Enable here", "Attiva qui")
    };
    if let Some(error) = error {
        caption.push_str(&format!(
            "\n{error} {}",
            tr(
                "Your previous draft is shown below.",
                "Qui sotto vedi la bozza precedente."
            )
        ));
    } else if plan.is_some() {
        caption.push_str(tr(
            "\nPrivate preview. Nothing goes live until you save.",
            "\nAnteprima privata. Il messaggio si attiva solo dopo la conferma.",
        ));
    }
    let mut reply = g.render(settings, server, person)?.preview(caption);
    if error.is_none() {
        let (action, label) = if let Some(wizard) = plan {
            ("forward", wizard.next(g.kind))
        } else {
            ("save", save)
        };
        reply = reply.with_button(Button::main_action(control(action, id)?, label)?);
        if plan.is_none_or(|p| p.editing_review) {
            reply = reply.with_button(Button::action(
                control("channels", id)?,
                tr("Channel", "Canale"),
            )?);
        }
    }
    reply = reply.with_button(Button::action(
        control("edit", id)?,
        tr("Edit text", "Modifica testo"),
    )?);
    reply = reply.with_button(Button::action(
        control("image", id)?,
        tr("Image", "Immagine"),
    )?);
    if error.is_none() {
        if plan.is_none() && g.channel != *channel && g.enabled {
            reply = reply.with_button(Button::action(
                control("here", id)?,
                tr("Move here", "Sposta qui"),
            )?);
        }
        reply = reply.with_button(Button::action(
            control("style", id)?,
            tr("Next style", "Cambia stile"),
        )?);
        if plan.is_none() && g.enabled {
            reply = reply.with_button(Button::action(
                control("pause", id)?,
                tr("Pause", "Sospendi"),
            )?);
        }
    }
    reply = reply.with_button(Button::action(
        control("home", id)?,
        match plan {
            Some(p) if p.editing_review => tr("Discard edits", "Annulla modifiche"),
            Some(_) => tr("← Channel", "← Canale"),
            None => tr("Back", "Indietro"),
        },
    )?);
    Ok(if ctx.kind() != Some(InteractionKind::Form) {
        reply.update()
    } else {
        reply
    })
}

pub(super) fn editor(id: &MatadorId) -> Result<Reply> {
    let form = Form::new(
        control("submit", id)?,
        tr("Edit greeting", "Modifica saluto"),
        vec![
            FormField::new(
                ComponentId::parse("title")?,
                tr("Title (1-80 characters)", "Titolo (1-80 caratteri)"),
                false,
            )?,
            FormField::new(
                ComponentId::parse("body")?,
                tr(
                    "Message (1-800): {username}, {server_name}, {user_id}, {server_id}",
                    "Testo (1-800): {username}, {server_name}, {user_id}, {server_id}",
                ),
                true,
            )?,
        ],
    )?;
    Ok(Reply::default().with_form(form))
}

pub(super) fn pause(id: &MatadorId, kind: super::Kind) -> Result<Reply> {
    let title = match kind {
        super::Kind::Welcome => tr("Pause Welcome?", "Sospendere il messaggio di benvenuto?"),
        super::Kind::Goodbye => tr("Pause Goodbye?", "Sospendere il messaggio di uscita?"),
    };
    let message = tr(
        "I'll stop sending this greeting. Your saved settings stay, but you'll lose unsaved edits.",
        "L'invio si fermerà. Potrai riattivarlo con le impostazioni salvate. Le modifiche in corso andranno perse.",
    );
    Ok(ui::note(title, message)
        .update()
        .with_button(Button::main_action(
            control("confirm", id)?,
            tr("Confirm pause", "Conferma pausa"),
        )?)
        .with_button(Button::action(
            control("back", id)?,
            tr("Keep editing", "Torna alla bozza"),
        )?))
}

pub(super) fn saved(greeting: &Greeting, destination: &str, icons: &Icons) -> Reply {
    let (status, message) = match (greeting.enabled, greeting.kind) {
        (true, super::Kind::Welcome) => (
            tr("is on", "attivo"),
            tr(
                "I'll greet new members when they join.",
                "Invierò il messaggio quando entra qualcuno.",
            ),
        ),
        (true, super::Kind::Goodbye) => (
            tr("is on", "attivo"),
            tr(
                "I'll post a goodbye when someone leaves.",
                "Invierò il messaggio quando qualcuno lascia il server.",
            ),
        ),
        (false, _) => (
            tr("is paused", "in pausa"),
            tr(
                "Your text is saved. You can turn it back on anytime.",
                "Ho conservato il testo. Puoi riattivare il saluto in qualsiasi momento.",
            ),
        ),
    };
    let subject = match greeting.kind {
        super::Kind::Welcome => tr("Welcome", "Messaggio di benvenuto"),
        super::Kind::Goodbye => tr("Goodbye", "Messaggio di uscita"),
    };
    let title = if greeting.enabled {
        format!("{subject} · {status} · {destination}")
    } else {
        format!("{subject} · {status}")
    };
    ui::note(&title, &icons.text(Icon::Check, message))
        .with_button(ui::button(OPEN, tr("Server settings", "Impostazioni")))
        .update()
}
