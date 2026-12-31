use torero::components::{Card, Form, FormField};
use torero::{Context, Reply};

use super::{Action, Desk, Scope, Ticket, Topic, triage};
use crate::app::language::tr;
use crate::app::session::{age, denied, display};
use crate::app::ui;

const QUEUE: &str = "desk:list:queue:open:0";
const MINE: &str = "desk:list:mine:open:0";

pub(super) fn form(ctx: &Context, topic: Option<&Topic>) -> Reply {
    let mut fields = Vec::new();
    if topic.is_some() {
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
            topic.map(|t| t.question.as_str()).unwrap_or(tr(
                "Message (1–800), no passwords",
                "Messaggio (1–800), niente password",
            )),
            true,
        )
        .expect("message"),
    );
    let title = topic
        .map(|t| t.label.as_str())
        .unwrap_or(tr("Reply", "Rispondi"));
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
        "Check your open ticket for this topic or reopen the latest panel. You can have one open request per category.",
        "Controlla le richieste in corso o riapri il pannello aggiornato. Puoi avere un ticket aperto per categoria."))
        .with_button(ui::button("desk",tr("My tickets","I miei ticket")))
}

pub(super) fn paused() -> Reply {
    ui::note(
        intake(false),
        tr(
            "You can still reply to open requests.",
            "Puoi ancora rispondere ai ticket aperti.",
        ),
    )
    .with_button(ui::button("desk", tr("My tickets", "I miei ticket")))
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

fn rooms_status_label(template: &super::Template) -> String {
    let Some(cfg) = &template.rooms else {
        return tr("Off", "Disattivato").to_owned();
    };
    let auto = match cfg.retention.as_ref() {
        Some(r) => super::rooms::retention_label(r.hours),
        None => tr("Off", "Disattivato"),
    };
    format!("{} · {} · {auto}", tr("On", "Attivo"), cfg.prefix)
}

fn intake(enabled: bool) -> &'static str {
    if enabled {
        tr("Accepting new tickets", "Si accettano nuove richieste")
    } else {
        tr("New tickets paused", "Nuove richieste sospese")
    }
}

impl Desk {
    pub(super) async fn summary(&self, scope: &Scope) -> sqlx::Result<Reply> {
        let (open, waiting, free, assigned, urgent) = self.tickets.counts(scope).await?;
        let mut card = Card::new()
            .title(tr("Queue overview", "Riepilogo coda"))
            .text(tr(
                "Open tickets only. One ticket can appear in several groups.",
                "Solo ticket aperti. Lo stesso ticket può comparire in più gruppi.",
            ));
        let mut reply = Reply::default().private().without_previews();
        for (filter, label, count) in [
            ("queue", tr("All open", "Tutti gli aperti"), open),
            (
                "waiting",
                tr("Awaiting staff", "In attesa dello staff"),
                waiting,
            ),
            ("free", tr("Unassigned", "Da assegnare"), free),
            ("assigned", tr("Assigned to me", "Assegnati a me"), assigned),
            ("urgent", tr("Urgent", "Urgenti"), urgent),
        ] {
            card = card.field(label, count.to_string());
            if count > 0 || filter == "queue" {
                reply = reply.with_button(ui::button(&format!("desk:list:{filter}:open:0"), label));
            }
        }
        Ok(reply
            .with_card(
                ui::illustrated(card, self.settings.ticket_desk_scene())
                    .expect("validated ticket artwork"),
            )
            .with_button(ui::button("desk:summary", tr("Refresh", "Aggiorna"))))
    }

    pub(super) async fn settings_view(&self, scope: &Scope) -> sqlx::Result<Reply> {
        let (enabled, rev) = self.tickets.policy(scope).await?;
        let description = tr(
            "Only the requester and staff can read a ticket. Pausing blocks new and reopened tickets, not replies.",
            "Ogni ticket è privato tra chi lo apre e lo staff. La pausa blocca nuove richieste e riaperture, ma non le risposte.",
        );
        let action = if enabled {
            tr("Pause requests", "Sospendi richieste")
        } else {
            tr("Resume requests", "Riprendi richieste")
        };
        let template = self.tickets.template(scope).await?;
        let categories = template
            .topics()
            .into_iter()
            .filter(|t| t.active)
            .map(|t| t.label)
            .collect::<Vec<_>>()
            .join(" / ");
        let header = Card::new().title(intake(enabled)).text(description);
        let mut panel=Card::new().title(tr("Public panel","Pannello pubblico"))
            .field(tr("Categories","Categorie"),categories)
            .field(tr("Layout","Formato"),if template.compact{tr("Menu","Menu")}else{tr("Buttons","Pulsanti")})
            .field(tr("Private channels","Canali privati"),rooms_status_label(&template))
            .field(tr("Additional operators","Operatori aggiunti"),template.agents.len().to_string())
            .footer(tr("Open settings in the destination channel. Changes do not edit old posts.","Apri le impostazioni nel canale di destinazione. I pannelli già pubblicati non cambiano."));
        if let Some(color) = template.color.as_deref() {
            panel = panel.field(tr("Card color", "Colore della scheda"), color);
        }
        Ok(ui::private(
            ui::illustrated(header, self.settings.ticket_desk_scene())
                .expect("validated ticket picture"),
        )
        .with_card(panel)
        .with_button(ui::primary(
            "desk:edit:preview",
            tr("Preview panel", "Anteprima pannello"),
        ))
        .with_button(ui::button(
            "desk:edit:copy",
            tr("Title and text", "Titolo e testo"),
        ))
        .with_button(ui::button("desk:edit:picture", tr("Artwork", "Immagine")))
        .with_button(ui::button(
            "desk:edit:color",
            tr("Card color", "Colore della scheda"),
        ))
        .with_button(ui::button(
            "desk:edit:footer",
            tr("Footer", "Piè di pagina"),
        ))
        .with_button(ui::button(
            &format!("desk:edit:layout:{}", template.revision),
            if template.compact {
                tr("Use buttons", "Usa pulsanti")
            } else {
                tr("Use menu", "Usa menu")
            },
        ))
        .with_button(ui::button(
            "desk:edit:categories",
            tr("Categories", "Categorie"),
        ))
        .with_button(ui::button("desk:edit:team", tr("Operators", "Operatori")))
        .with_button(ui::primary(
            "desk:room:setup",
            tr("Private channels", "Canali privati"),
        ))
        .with_button(ui::button(QUEUE, tr("Staff queue", "Coda dello staff")))
        .with_button(ui::button(&format!("desk:intake:{rev}"), action))
        .with_button(ui::button("open-setup", tr("Setup", "Configurazione"))))
    }

    pub(super) async fn list(
        &self,
        scope: &Scope,
        staff: bool,
        mode: &str,
        closed: bool,
        page: u32,
    ) -> sqlx::Result<Reply> {
        let queue = mode != "mine";
        if (queue && !staff) || !triage::valid_filter(mode) {
            return Ok(denied());
        }
        // Old archive buttons can still carry an open-queue filter.
        let mode = if queue && closed { "queue" } else { mode };
        let (enabled, _) = self.tickets.policy(scope).await?;
        let rows = self.tickets.list(scope, mode, closed, page).await?;
        let title = match (queue, closed) {
            (true, true) => tr("Staff archive", "Archivio dello staff"),
            (true, false) => tr("Staff queue", "Coda dello staff"),
            (false, true) => tr("My closed tickets", "I miei ticket chiusi"),
            (false, false) => tr("My tickets", "I miei ticket"),
        };
        let text = if closed {
            tr(
                "Read a closed ticket or return to open tickets.",
                "Leggi un ticket chiuso o torna a quelli aperti.",
            )
        } else if queue {
            tr(
                "Claim a request before replying. Check back here for updates.",
                "Prendi in carico una richiesta per rispondere. Torna qui per gli aggiornamenti.",
            )
        } else {
            tr(
                "Only you and staff see your conversation. Open one ticket per topic.",
                "Solo tu e lo staff potete leggere la conversazione. Puoi aprire un ticket per argomento.",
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
            card = card.field(
                tr("Ticket", "Ticket"),
                tr("No requests here.", "Nessuna richiesta qui."),
            );
        }
        let art = if closed {
            self.settings.ticket_closed_scene()
        } else {
            self.settings.ticket_open_scene()
        };
        let mut reply = ui::private(ui::illustrated(card, art).expect("validated ticket artwork"));
        if !closed && !queue && enabled {
            reply = reply.with_button(ui::primary("desk:topics", tr("New ticket", "Nuovo ticket")));
        }
        if !closed && queue {
            let template = self.tickets.template(scope).await?;
            reply = reply
                .with_menu(triage::filters(mode, &template))
                .with_button(ui::button(
                    "desk:summary",
                    tr("Queue overview", "Riepilogo coda"),
                ));
        }
        for (index, ticket) in rows.iter().take(5).enumerate() {
            let num = ticket
                .number
                .map(|n| format!("#{n}"))
                .unwrap_or_else(|| format!("{}.", index + 1));
            let mut item = Card::new()
                .title(format!("{num} {}", display(&ticket.subject)))
                .text(format!(
                    "{} · {}",
                    status(ticket, scope),
                    age(ticket.updated)
                ));
            if queue {
                item = item.field(ticket.topic(), ticket.priority_label());
                item = item.footer(format!(
                    "ID {} · {}: {}",
                    ticket.requester,
                    tr("Staff", "Staff"),
                    ticket
                        .assigned
                        .as_deref()
                        .unwrap_or(tr("Unassigned", "Da assegnare"))
                ));
            } else {
                item = item.footer(ticket.topic());
            }
            reply = reply.with_card(item).with_button(ui::button(
                &format!("desk:view:{}:0", ticket.id),
                &format!("{} {num}", tr("Read", "Leggi")),
            ));
        }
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
                    "desk:list:{}:{}:0",
                    if queue { "queue" } else { "mine" },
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
        if !queue && !closed {
            reply = reply.with_button(ui::button("desk:alerts", tr("Notifications", "Notifiche")));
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
            .title(format!(
                "{} · {}",
                ticket.reference(),
                display(&ticket.subject)
            ))
            .text(status(&ticket, scope))
            .footer(ticket.topic());
        if staff {
            header = header.field("ID", ticket.requester.clone());
            if !ticket.requester(scope) {
                header = header.field(tr("Priority", "Priorità"), ticket.priority_label());
            }
        }
        if let Some(person) = &ticket.assigned {
            header = header.field(tr("Staff", "Staff"), person);
        }
        let art = if ticket.closed {
            self.settings.ticket_closed_scene()
        } else {
            self.settings.ticket_open_scene()
        };
        let mut reply =
            ui::private(ui::illustrated(header, art).expect("validated ticket artwork"));
        for (actor, event, body, time) in rows.iter().take(4).rev() {
            let label = if actor == scope.person.as_str() {
                tr("You", "Tu")
            } else if actor == &ticket.requester {
                tr("Requester", "Richiedente")
            } else {
                tr("Staff", "Staff")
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
            if staff && !ticket.requester(scope) {
                if ticket.allows(scope, staff, Action::Message("")) {
                    reply = reply.with_button(ui::button(
                        &format!("desk:answers:{id}:{}", ticket.revision),
                        tr("Saved answers", "Risposte salvate"),
                    ));
                }
                reply = reply.with_button(ui::button(
                    &format!("desk:work:tools:{id}"),
                    tr("Staff tools", "Strumenti staff"),
                ));
            } else if ticket.closed && ticket.requester(scope) {
                reply = reply.with_button(ui::button(
                    &format!("desk:work:feedback:{id}"),
                    tr("Rate support", "Valuta l'assistenza"),
                ));
            }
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
