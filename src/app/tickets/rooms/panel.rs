use torero::Reply;
use torero::components::Card;
use torero::messages::MessagePayload;

use super::Room;
use crate::app::language::tr;
use crate::app::session::{self, display};
use crate::app::ui;
use crate::config::ServerSettings;

/// State art for the first card only, with the wider feature art as the
/// fallback for installs pre-dating the scene artwork.
fn state_art<'a>(settings: &'a ServerSettings, room: &Room) -> Option<&'a str> {
    match room.state.as_str() {
        "closed" => settings.ticket_closed_scene(),
        "archived" | "removed" => settings.ticket_archive_scene(),
        _ => settings.ticket_open_scene(),
    }
}

fn illustrated_header(settings: &ServerSettings, room: &Room) -> Card {
    ui::illustrated(header(room), state_art(settings, room)).expect("validated ticket artwork")
}

fn state_label(room: &Room) -> &'static str {
    match room.state.as_str() {
        "open" => tr("Open", "Aperto"),
        "closed" => tr("Closed", "Chiuso"),
        "archived" => tr("Archived", "Archiviato"),
        "uncertain" => tr("Check needed", "Da verificare"),
        "creating" => tr("Opening", "In apertura"),
        _ => tr("Removed", "Rimosso"),
    }
}

fn header(room: &Room) -> Card {
    let mut card = Card::new()
        .title(format!("#{} {}", room.number, display(&room.subject)))
        .text(format!(
            "{} · {} · {}",
            display(&room.topic),
            state_label(room),
            session::age(room.updated)
        ))
        .footer(format!("ID {}", room.requester));
    if let Some(staff) = &room.assigned {
        card = card.field(tr("Staff", "Staff"), staff);
    }
    if room.priority > 0 {
        card = card.field(
            tr("Priority", "Priorità"),
            super::tools::priority_label(room.priority),
        );
    }
    if matches!(room.state.as_str(), "closed" | "archived")
        && let Some(reason) = &room.reason
    {
        card = card.field(tr("Close reason", "Motivo di chiusura"), display(reason));
    }
    card
}

fn request_body(room: &Room) -> Card {
    Card::new()
        .title(tr("Request", "Richiesta"))
        .text(display(&room.body))
}

fn conversation(room: &Room) -> Card {
    let text = match room.state.as_str() {
        "open" => tr(
            "Reply here. Staff and invited participants can read the conversation.",
            "Rispondi qui. Lo staff e i partecipanti invitati possono leggere la conversazione.",
        ),
        "closed" if room.delete_after.is_some() => tr(
            "This ticket is closed. The conversation is read-only and the channel will be removed automatically after verified export.",
            "Questo ticket è chiuso. La conversazione è in sola lettura e il canale sarà rimosso automaticamente dopo l'esportazione verificata.",
        ),
        "closed" => tr(
            "This ticket is closed. The conversation is read-only until it is reopened.",
            "Questo ticket è chiuso. La conversazione è in sola lettura finché non viene riaperto.",
        ),
        "archived" => tr(
            "This ticket is archived. The requester no longer has access.",
            "Questo ticket è archiviato. Chi lo ha aperto non ha più accesso.",
        ),
        _ => tr(
            "This ticket channel is being prepared.",
            "Questo canale ticket è in preparazione.",
        ),
    };
    Card::new()
        .title(tr("Ticket channel", "Canale del ticket"))
        .text(text)
}

/// The persistent in-channel panel. Never includes internal notes or
/// interaction-scoped secrets; buttons carry the ticket revision. Archived
/// panels clear every button explicitly so the edit cannot keep stale ones.
pub fn panel(settings: &ServerSettings, room: &Room) -> MessagePayload {
    let mut payload = MessagePayload::default()
        .with_card(illustrated_header(settings, room))
        .without_previews();
    let mut actionable = false;
    if room.open() && room.pending.is_none() {
        actionable = true;
        if room.assigned.is_none() {
            payload = payload.with_button(ui::button(
                &format!("desk:room:claim:{}:{}", room.id, room.revision),
                tr("Claim", "Prendi in carico"),
            ));
        }
        payload = payload
            .with_button(ui::button(
                &format!("desk:room:close:{}:{}", room.id, room.revision),
                tr("Close ticket", "Chiudi ticket"),
            ))
            .with_button(ui::button(
                &format!("desk:room:manage:{}:{}", room.id, room.revision),
                tr("Manage", "Gestisci"),
            ));
    } else if room.state == "closed" && room.pending.is_none() {
        // The shared panel never decides who may reopen or archive: it only
        // offers the staff controls entry point and the route authorizes
        // against fresh evidence every time.
        actionable = true;
        payload = payload.with_button(ui::button(
            &format!("desk:room:manage:{}:{}", room.id, room.revision),
            tr("Staff controls", "Controlli staff"),
        ));
    }
    if room.state == "archived" && room.pending.is_none() {
        // Only staff can read an archived channel, so the Manage control is
        // safe on the shared panel; the route still gates on fresh evidence.
        actionable = true;
        payload = payload.with_button(ui::button(
            &format!("desk:room:manage:{}:{}", room.id, room.revision),
            tr("Manage", "Gestisci"),
        ));
    }
    // Export and delete locks never offer a blind retry: their outcome is
    // verified manually through the status surfaced in Manage and /ticket.
    let retryable = room
        .pending
        .as_deref()
        .is_some_and(|p| !matches!(p, "export" | "delete"));
    if retryable {
        actionable = true;
        payload = payload.with_button(ui::button(
            &format!("desk:room:retry:{}:{}", room.id, room.revision),
            tr("Retry update", "Riprova aggiornamento"),
        ));
    }
    if !actionable {
        payload = payload.clear_buttons();
    }
    payload
        .with_card(request_body(room))
        .with_card(conversation(room))
}

pub fn reference(room: &Room) -> String {
    if let Some(channel) = &room.channel {
        format!("<#{channel}>")
    } else {
        format!("`{}`", room.named())
    }
}

/// Private recovery view shown by /ticket inside the ticket channel or to the
/// requester elsewhere. Carries the same scoped controls as the panel.
pub fn controls(settings: &ServerSettings, room: &Room, staff: bool) -> Reply {
    let mut reply = ui::private(illustrated_header(settings, room)).without_previews();
    if room.open() && room.pending.is_none() {
        if staff && room.assigned.is_none() {
            reply = reply.with_button(ui::button(
                &format!("desk:room:claim:{}:{}", room.id, room.revision),
                tr("Claim", "Prendi in carico"),
            ));
        }
        reply = reply
            .with_button(ui::button(
                &format!("desk:room:close:{}:{}", room.id, room.revision),
                tr("Close ticket", "Chiudi ticket"),
            ))
            .with_button(ui::button(
                &format!("desk:room:manage:{}:{}", room.id, room.revision),
                tr("Manage", "Gestisci"),
            ));
    } else if room.state == "closed" && room.pending.is_none() {
        if staff {
            if room.delete_after.is_none_or(|at| at > session::now()) {
                reply = reply.with_button(ui::button(
                    &format!("desk:room:reopen:{}:{}", room.id, room.revision),
                    tr("Reopen", "Riapri"),
                ));
            }
            reply = reply
                .with_button(ui::button(
                    &format!("desk:room:archive:{}:{}", room.id, room.revision),
                    tr("Archive", "Archivia"),
                ))
                .with_button(ui::button(
                    &format!("desk:room:manage:{}:{}", room.id, room.revision),
                    tr("Manage", "Gestisci"),
                ));
        }
    } else if room.state == "archived" && staff && room.pending.is_none() {
        reply = reply.with_button(ui::button(
            &format!("desk:room:manage:{}:{}", room.id, room.revision),
            tr("Manage", "Gestisci"),
        ));
    }
    let retryable = room
        .pending
        .as_deref()
        .is_some_and(|p| !matches!(p, "export" | "delete"));
    if retryable && staff {
        reply = reply.with_button(ui::button(
            &format!("desk:room:retry:{}:{}", room.id, room.revision),
            tr("Retry update", "Riprova aggiornamento"),
        ));
    }
    if staff
        && room.state == "archived"
        && let Some(status) = super::tools::export_status(room)
    {
        reply = reply.with_card(Card::new().title(tr("Archive", "Archivio")).text(status));
    }
    reply
}

/// The creation is still in flight or uncertain; never claims a channel exists.
pub fn active_notice_pending() -> Reply {
    ui::note(
        tr("Opening your channel", "Apertura del canale"),
        tr(
            "Your request is registered. Check /ticket in a few moments; do not open another request.",
            "La tua richiesta è registrata. Controlla /ticket tra qualche istante; non aprire un'altra richiesta.",
        ),
    )
    .with_button(ui::button("desk", tr("My tickets", "I miei ticket")))
}

pub fn active_notice(settings: &ServerSettings, room: &Room) -> Reply {
    if room.channel.is_none() {
        return active_notice_pending();
    }
    let card = ui::illustrated(
        Card::new()
            .title(tr("Your ticket is open", "Il tuo ticket è aperto"))
            .text(format!(
                "{} · {}",
                reference(room),
                tr(
                    "Write in the ticket channel to reach staff.",
                    "Scrivi nel canale del ticket per contattare lo staff.",
                )
            )),
        settings.ticket_open_scene(),
    )
    .expect("validated ticket artwork");
    ui::private(card).with_button(ui::button("desk", tr("My tickets", "I miei ticket")))
}

/// `/ticket` inside the ticket channel rebuilds the controls even when the
/// stored panel message is missing or stale. Nothing about the request —
/// subject, body or controls — is shown to people who are neither the
/// requester nor staff, and an archived ticket denies the requester too.
pub fn recovery(
    settings: &ServerSettings,
    scope: &session::Scope,
    room: &Room,
    staff: bool,
) -> Reply {
    let owner = room.requester == scope.person.as_str();
    if !owner && !staff {
        return ui::note(
            tr("Private ticket channel", "Canale ticket privato"),
            tr(
                "Only the requester and staff can read this channel.",
                "Solo chi ha aperto il ticket e lo staff possono leggere questo canale.",
            ),
        );
    }
    if owner && !staff && room.state == "archived" {
        return ui::note(
            tr("Ticket archived", "Ticket archiviato"),
            tr(
                "This ticket is archived. Open a new request if you still need help.",
                "Questo ticket è archiviato. Apri una nuova richiesta se hai ancora bisogno.",
            ),
        );
    }
    let intro = tr(
        "Ticket controls for this channel.",
        "Controlli del ticket per questo canale.",
    );
    controls(settings, room, staff && !owner)
        .with_card(
            Card::new()
                .title(tr("Ticket channel", "Canale del ticket"))
                .text(intro),
        )
        .with_card(request_body(room))
}
