use torero::components::{Card, Form, FormField};
use torero::{Context, Reply};

use super::{Action, Desk, Scope, Ticket};
use crate::app::language::tr;
use crate::app::session::{age, denied, display};
use crate::app::ui;

const QUEUE: &str = "desk:list:queue:open:0";
const MINE: &str = "desk:list:mine:open:0";

pub(super) fn form(ctx: &Context, new: bool) -> Reply {
    let mut fields = Vec::new();
    if new {
        fields.push(
            FormField::new(
                ui::component("subject"),
                tr("Subject (1–64)", "Oggetto (1–64)"),
                false,
            )
            .expect("subject"),
        );
    }
    fields.push(
        FormField::new(
            ui::component("body"),
            tr(
                "Message (1–800), no passwords",
                "Messaggio (1–800), niente password",
            ),
            true,
        )
        .expect("message"),
    );
    let title = if new {
        tr("New ticket", "Nuovo ticket")
    } else {
        tr("Reply", "Rispondi")
    };
    Reply::default().with_form(
        Form::new(
            ui::component(&format!("desk:submit:{}", ctx.interaction_id())),
            title,
            fields,
        )
        .expect("ticket form"),
    )
}

pub(super) fn confirm(ctx: &Context, subject: &str) -> Reply {
    let id = ctx.interaction_id();
    ui::private(
        Card::new()
            .title(tr("Close ticket?", "Chiudere il ticket?"))
            .text(display(subject))
            .footer(tr(
                "The conversation will stay in the archive.",
                "La conversazione resterà nell'archivio.",
            )),
    )
    .with_button(ui::button(
        &format!("desk:confirm:{id}"),
        tr("Close ticket", "Chiudi ticket"),
    ))
    .with_button(ui::button(
        &format!("desk:cancel:{id}"),
        tr("Cancel", "Annulla"),
    ))
}

pub(super) fn invalid() -> Reply {
    ui::note(
        tr("Check your text", "Controlla il testo"),
        tr(
            "Use a one-line subject (1–64 characters) and a message (1–800).",
            "Usa una sola riga per l'oggetto (1–64 caratteri) e un messaggio di 1–800 caratteri.",
        ),
    )
    .with_button(ui::button("desk", tr("Back to tickets", "Torna ai ticket")))
}

pub(super) fn conflict() -> Reply {
    ui::note(tr("Ticket not opened","Ticket non aperto"),tr(
        "Only one open ticket per person is allowed. Check your tickets and whether staff are accepting requests.",
        "Puoi avere un solo ticket aperto. Controlla le richieste in corso e se lo staff ne accetta di nuove."))
        .with_button(ui::button("desk",tr("My tickets","I miei ticket")))
}

pub(super) fn refresh(id: &str) -> Reply {
    ui::note(
        tr("Ticket changed", "Ticket aggiornato"),
        tr(
            "Read the latest changes before continuing.",
            "Leggi gli aggiornamenti prima di proseguire.",
        ),
    )
    .with_button(ui::button(
        &format!("desk:view:{id}:0"),
        tr("Refresh", "Aggiorna"),
    ))
}

fn status(ticket: &Ticket, scope: &Scope) -> &'static str {
    if ticket.closed {
        tr("Closed", "Chiuso")
    } else if !ticket.waiting && ticket.requester(scope) {
        tr("Staff replied", "Lo staff ti ha risposto")
    } else if ticket.waiting {
        tr("Waiting for staff", "In attesa dello staff")
    } else {
        tr("Waiting for requester", "In attesa del richiedente")
    }
}

fn intake(enabled: bool) -> &'static str {
    if enabled {
        tr("Accepting new tickets", "Si accettano nuove richieste")
    } else {
        tr("New tickets paused", "Nuove richieste sospese")
    }
}

impl Desk {
    pub(super) async fn settings_view(&self, scope: &Scope) -> sqlx::Result<Reply> {
        let (enabled, rev) = self.tickets.policy(scope).await?;
        let description = tr(
            "Only the requester and configured staff can read a ticket here. Pausing stops new tickets and reopening. Existing conversations stay available.",
            "Solo chi apre il ticket e lo staff autorizzato possono leggerlo qui. La pausa blocca le nuove richieste e le riaperture. Potete continuare a rispondere ai ticket aperti.",
        );
        let action = if enabled {
            tr("Pause requests", "Sospendi richieste")
        } else {
            tr("Resume requests", "Riprendi richieste")
        };
        Ok(ui::note(intake(enabled), description)
            .with_button(ui::button(QUEUE, tr("Staff queue", "Coda dello staff")))
            .with_button(ui::button(&format!("desk:intake:{rev}"), action))
            .with_button(ui::button("open-setup", tr("Setup", "Configurazione"))))
    }

    pub(super) async fn list(
        &self,
        scope: &Scope,
        staff: bool,
        queue: bool,
        closed: bool,
        page: u32,
    ) -> sqlx::Result<Reply> {
        if queue && !staff {
            return Ok(denied());
        }
        let (enabled, _) = self.tickets.policy(scope).await?;
        let rows = self.tickets.list(scope, queue, closed, page).await?;
        let title = match (queue, closed) {
            (true, true) => tr("Staff archive", "Archivio dello staff"),
            (true, false) => tr("Staff queue", "Coda dello staff"),
            (false, true) => tr("My closed tickets", "I miei ticket chiusi"),
            (false, false) => tr("My tickets", "I miei ticket"),
        };
        let text = if queue {
            tr(
                "Claim a request before replying. Check back here for updates.",
                "Prendi in carico una richiesta per rispondere. Torna qui per gli aggiornamenti.",
            )
        } else {
            tr(
                "Only you and authorized staff can read these messages here. Use /ticket to check replies. No DMs.",
                "Solo tu e lo staff autorizzato potete leggere questi messaggi qui. Torna su /ticket per le risposte. Non invio messaggi diretti.",
            )
        };
        let mut card = Card::new().title(title).text(text).footer(intake(enabled));
        if staff && !closed {
            card = card.field(
                tr("Awaiting staff", "Da gestire"),
                self.tickets.waiting(scope).await?.to_string(),
            );
        }
        if rows.is_empty() {
            card = card.field("Ticket", tr("No requests here.", "Nessuna richiesta qui."));
        }
        let mut reply = ui::private(card);
        if rows.is_empty() && !closed && !queue && enabled {
            reply = reply.with_button(ui::primary("desk:new", tr("New ticket", "Nuovo ticket")));
        }
        for (index, ticket) in rows.iter().take(5).enumerate() {
            let num = index + 1;
            let mut item = Card::new()
                .title(format!("{num}. {}", display(&ticket.subject)))
                .text(format!(
                    "{} · {}",
                    status(ticket, scope),
                    age(ticket.updated)
                ));
            if queue {
                item = item.footer(format!(
                    "ID {} · Staff: {}",
                    ticket.requester,
                    ticket
                        .assigned
                        .as_deref()
                        .unwrap_or(tr("Unassigned", "Da assegnare"))
                ));
            }
            reply = reply.with_card(item).with_button(ui::button(
                &format!("desk:view:{}:0", ticket.id),
                &format!("{} {num}", tr("Read", "Leggi")),
            ));
        }
        let mode = if queue { "queue" } else { "mine" };
        let which = if closed { "closed" } else { "open" };
        let list = |p: u32| format!("desk:list:{mode}:{which}:{p}");
        if page > 0 {
            reply = reply.with_button(ui::button(&list(page - 1), tr("Previous", "Precedente")));
        }
        if rows.len() > 5 {
            reply = reply.with_button(ui::button(&list(page + 1), tr("Next", "Successiva")));
        }
        reply = reply
            .with_button(ui::button(&list(page), tr("Refresh", "Aggiorna")))
            .with_button(ui::button(
                &format!(
                    "desk:list:{mode}:{}:0",
                    if closed { "open" } else { "closed" }
                ),
                if closed {
                    tr("Open tickets", "Ticket aperti")
                } else {
                    tr("Archive", "Archivio")
                },
            ));
        if staff {
            reply = reply.with_button(if queue {
                ui::button(MINE, tr("My tickets", "I miei ticket"))
            } else {
                ui::button(QUEUE, tr("Staff queue", "Coda dello staff"))
            });
        }
        Ok(reply)
    }

    pub(super) async fn read(
        &self,
        scope: &Scope,
        staff: bool,
        id: &str,
        page: u32,
    ) -> sqlx::Result<Reply> {
        let Some(ticket) = self.tickets.find(scope, id, staff).await? else {
            return Ok(denied());
        };
        let rows = self.tickets.entries(scope, &ticket, page).await?;
        if rows.is_empty() {
            return Ok(refresh(id));
        }
        let mut header = Card::new()
            .title(display(&ticket.subject))
            .text(status(&ticket, scope))
            .footer(format!("Ticket {id}"));
        if staff {
            header = header.field("ID", ticket.requester.clone());
        }
        if let Some(person) = &ticket.assigned {
            header = header.field("Staff", person);
        }
        let mut reply = ui::private(header);
        for (actor, event, body, time) in rows.iter().take(4).rev() {
            let label = if actor == scope.person.as_str() {
                tr("You", "Tu")
            } else if actor == &ticket.requester {
                tr("Requester", "Richiedente")
            } else {
                "Staff"
            };
            let text = match event.as_str() {
                "claim" => tr("Ticket claimed.", "Ticket preso in carico.").into(),
                "release" => tr("Returned to the queue.", "Ticket rimesso in coda.").into(),
                "close" => tr("Ticket closed.", "Ticket chiuso.").into(),
                "reopen" => tr("Ticket reopened.", "Ticket riaperto.").into(),
                _ => display(body),
            };
            let mut card = Card::new()
                .title(format!("{label} · {}", age(*time)))
                .text(text);
            if staff {
                card = card.footer(format!("ID {actor}"));
            }
            reply = reply.with_card(card);
        }
        if page == 0 {
            for (action, label) in [
                (Action::Claim, tr("Claim", "Prendi in carico")),
                (Action::Message(""), tr("Reply", "Rispondi")),
                (Action::Release, tr("Return to queue", "Rimetti in coda")),
                (Action::Close, tr("Close ticket", "Chiudi ticket")),
                (Action::Reopen, tr("Reopen", "Riapri")),
            ] {
                if !ticket.allows(scope, staff, action) {
                    continue;
                }
                if matches!(action, Action::Reopen) && !self.tickets.policy(scope).await?.0 {
                    continue;
                }
                let op = if matches!(action, Action::Message(_)) {
                    "reply"
                } else {
                    action.key()
                };
                reply = reply.with_button(ui::button(
                    &format!("desk:{op}:{id}:{}", ticket.revision),
                    label,
                ));
            }
        }
        if rows.len() > 4 {
            reply = reply.with_button(ui::button(
                &format!("desk:view:{id}:{}", page + 1),
                tr("Older", "Precedenti"),
            ));
        }
        if page > 0 {
            reply = reply.with_button(ui::button(
                &format!("desk:view:{id}:{}", page - 1),
                tr("Newer", "Più recenti"),
            ));
        }
        reply = reply.with_button(ui::button(
            &format!("desk:view:{id}:0"),
            tr("Refresh", "Aggiorna"),
        ));
        Ok(if staff && !ticket.requester(scope) {
            reply.with_button(ui::button(QUEUE, tr("Staff queue", "Coda dello staff")))
        } else {
            reply.with_button(ui::button(MINE, tr("My tickets", "I miei ticket")))
        })
    }
}
