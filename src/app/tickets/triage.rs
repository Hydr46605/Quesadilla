use sqlx::Result;
use torero::components::{Card, Menu, MenuChoice};
use torero::{Context, Reply};

use super::{Desk, Prompt, Scope, Template, Ticket, editor, session, view};
use crate::app::language::tr;
use crate::app::ui;

const FILTERS: [&str; 5] = ["queue", "waiting", "free", "assigned", "urgent"];

pub(super) fn valid_filter(mode: &str) -> bool {
    mode == "mine"
        || FILTERS.contains(&mode)
        || matches!(mode, "c0" | "c1" | "c2" | "c3" | "c4" | "c5")
}

pub(super) fn filters(mode: &str, template: &Template) -> Menu {
    let labels = [
        tr("All open", "Tutti gli aperti"),
        tr("Awaiting staff", "In attesa dello staff"),
        tr("Unassigned", "Da assegnare"),
        tr("Assigned to me", "Assegnati a me"),
        tr("Urgent", "Urgenti"),
    ];
    let mut choices = Vec::new();
    let mut hint = tr("Filter tickets", "Filtra ticket").to_owned();
    for (id, label) in FILTERS
        .into_iter()
        .zip(labels)
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .chain(
            template
                .topics()
                .into_iter()
                .enumerate()
                .map(|(i, t)| (format!("c{i}"), t.label)),
        )
    {
        if mode == id {
            hint = label.clone();
        }
        choices.push(MenuChoice::new(id, label).expect("validated category"));
    }
    Menu::new(ui::component("desk:filter"), Some(hint), choices).expect("bounded ticket filters")
}

fn priority(level: i64) -> &'static str {
    match level {
        2 => tr("Urgent", "Urgente"),
        1 => tr("High", "Alta"),
        _ => tr("Normal", "Normale"),
    }
}

impl Ticket {
    pub fn priority_label(&self) -> &'static str {
        priority(self.priority)
    }
    pub fn reference(&self) -> String {
        self.number
            .map(|n| format!("#{n}"))
            .unwrap_or_else(|| format!("{} {}", tr("Ticket", "Ticket"), self.id))
    }
    pub fn topic(&self) -> &str {
        if self.category_name.is_empty() {
            tr("Support", "Assistenza")
        } else {
            &self.category_name
        }
    }
    fn back(&self, reply: Reply) -> Reply {
        reply.with_button(ui::button(
            &format!("desk:view:{}:0", self.id),
            tr("Conversation", "Conversazione"),
        ))
    }
    fn tools(&self) -> Reply {
        let mut card = Card::new()
            .title(format!("{} · {}", self.reference(), self.topic()))
            .text(tr(
                "Notes and priority are only visible to staff.",
                "Solo lo staff vede le note e la priorità.",
            ))
            .field(tr("Priority", "Priorità"), self.priority_label());
        if let Some(stars) = self.rating {
            card = card.field(tr("Rating", "Valutazione"), format!("{stars}/5"));
        }
        let mut reply = ui::private(card).with_button(ui::button(
            &format!("desk:work:notes:{}:0", self.id),
            tr("Internal notes", "Note interne"),
        ));
        if !self.closed {
            for level in 0..=2 {
                if self.priority != level {
                    reply = reply.with_button(ui::button(
                        &format!("desk:work:priority:{}:{}:{level}", self.id, self.revision),
                        priority(level),
                    ));
                }
            }
        }
        self.back(reply)
    }
    fn feedback(&self) -> Reply {
        if let Some(score) = self.rating {
            return self.back(ui::note(
                tr("Thanks for your feedback", "Grazie per il tuo parere"),
                &format!("{score}/5"),
            ));
        }
        let mut reply = ui::note(
            tr("How did we do?", "Come ti sei trovato?"),
            tr(
                "1 = poor, 5 = excellent. Your rating is visible to staff.",
                "1 = male, 5 = benissimo. Lo staff vedrà il tuo voto.",
            ),
        );
        for score in 1..=5 {
            reply = reply.with_button(ui::button(
                &format!("desk:work:rate:{}:{}:{score}", self.id, self.revision),
                &score.to_string(),
            ));
        }
        self.back(reply)
    }
}

impl Desk {
    pub async fn triage(
        &self,
        ctx: &Context,
        scope: &Scope,
        staff: bool,
        args: &[&str],
    ) -> Result<Reply> {
        let [op, id, rest @ ..] = args else {
            return Ok(session::stale());
        };
        let Some(mut ticket) = self.tickets.find(scope, id, staff).await? else {
            return Ok(session::denied());
        };
        let owner = ticket.requester(scope);
        if !owner && !staff {
            return Ok(session::denied());
        }
        let reply = match (*op, rest) {
            ("feedback", []) if owner && ticket.closed => ticket.feedback(),
            ("rate", [revision, score]) if owner && ticket.closed && ticket.rating.is_none() => {
                let Ok(score @ 1..=5) = score.parse::<i64>() else {
                    return Ok(session::stale());
                };
                if revision.parse().ok() != Some(ticket.revision) {
                    return Ok(view::refresh(id));
                }
                let result = sqlx::query(
                    "UPDATE tickets SET rating=$1 WHERE server_id=$2 AND ticket_id=$3
                    AND requester=$4 AND closed=1 AND rating IS NULL AND revision=$5",
                )
                .bind(score)
                .bind(scope.server.as_str())
                .bind(*id)
                .bind(scope.person.as_str())
                .bind(ticket.revision)
                .execute(&self.tickets.0)
                .await?;
                if result.rows_affected() != 1 {
                    return Ok(view::refresh(id));
                }
                ticket.rating = Some(score);
                ticket.feedback()
            }
            _ if owner || !staff => session::denied(),
            ("tools", []) => ticket.tools(),
            ("notes", [page]) => {
                let Ok(page) = page.parse::<u32>() else {
                    return Ok(session::stale());
                };
                self.notes(scope, &ticket, page).await?
            }
            ("note", [rev]) if !ticket.closed && rev.parse().ok() == Some(ticket.revision) => {
                if !self
                    .pending
                    .offer(scope, ctx, Prompt::Note(ticket.id, ticket.revision))
                    .await
                {
                    return Ok(session::stale());
                }
                editor::form(
                    ctx,
                    tr("Staff only", "Solo per lo staff"),
                    &[(
                        "note",
                        tr("Internal note (500)", "Nota interna (500)"),
                        true,
                    )],
                )
            }
            ("priority", [rev, level])
                if !ticket.closed && rev.parse().ok() == Some(ticket.revision) =>
            {
                let Ok(level @ 0..=2) = level.parse::<i64>() else {
                    return Ok(session::stale());
                };
                let result = sqlx::query(
                    "UPDATE tickets SET priority=$1,revision=revision+1
                    WHERE server_id=$2 AND ticket_id=$3 AND closed=0 AND revision=$4",
                )
                .bind(level)
                .bind(scope.server.as_str())
                .bind(*id)
                .bind(ticket.revision)
                .execute(&self.tickets.0)
                .await?;
                if result.rows_affected() != 1 {
                    return Ok(view::refresh(id));
                }
                ticket.priority = level;
                ticket.revision += 1;
                ticket.tools()
            }
            _ => view::refresh(id),
        };
        Ok(reply)
    }

    async fn notes(&self, scope: &Scope, ticket: &Ticket, page: u32) -> Result<Reply> {
        let rows=sqlx::query_as::<_,(String,String,i64)>("SELECT author,body,created_at FROM ticket_notes
            WHERE server_id=$1 AND ticket_id=$2 ORDER BY created_at DESC,note_id DESC LIMIT 5 OFFSET $3")
            .bind(scope.server.as_str()).bind(&ticket.id).bind(i64::from(page)*4).fetch_all(&self.tickets.0).await?;
        let mut reply = ui::note(
            &format!(
                "{} · {}",
                ticket.reference(),
                tr("Internal notes", "Note interne")
            ),
            if rows.is_empty() {
                tr(
                    "No staff notes yet.",
                    "Lo staff non ha ancora scritto note.",
                )
            } else {
                tr(
                    "Not shared with the requester.",
                    "Queste note non vengono inviate al richiedente.",
                )
            },
        );
        for (author, body, created) in rows.iter().take(4) {
            reply = reply.with_card(
                Card::new()
                    .title(format!("{author} · {}", session::age(*created)))
                    .text(session::display(body)),
            );
        }
        if !ticket.closed {
            reply = reply.with_button(ui::primary(
                &format!("desk:work:note:{}:{}", ticket.id, ticket.revision),
                tr("Add note", "Aggiungi nota"),
            ));
        }
        if page > 0 {
            reply = reply.with_button(ui::button(
                &format!("desk:work:notes:{}:{}", ticket.id, page - 1),
                tr("Newer", "Più recenti"),
            ));
        }
        if rows.len() > 4 {
            reply = reply.with_button(ui::button(
                &format!("desk:work:notes:{}:{}", ticket.id, page + 1),
                tr("Older", "Precedenti"),
            ));
        }
        Ok(ticket.back(reply))
    }

    pub async fn save_note(
        &self,
        ctx: &Context,
        scope: &Scope,
        id: &str,
        rev: i64,
    ) -> Result<Reply> {
        let Some(note) = session::input(ctx, "note", 500) else {
            return Ok(view::invalid());
        };
        let Some(ticket) = self.tickets.find(scope, id, true).await? else {
            return Ok(session::denied());
        };
        if ticket.requester(scope) || ticket.closed || ticket.revision != rev {
            return Ok(view::refresh(id));
        }
        let result = sqlx::query(
            "INSERT INTO ticket_notes(server_id,ticket_id,note_id,author,body,created_at)
            SELECT server_id,ticket_id,$1,$2,$3,$4 FROM tickets
            WHERE server_id=$5 AND ticket_id=$6 AND revision=$7 AND closed=0 AND requester<>$2
            ON CONFLICT DO NOTHING",
        )
        .bind(ctx.interaction_id().as_str())
        .bind(scope.person.as_str())
        .bind(note)
        .bind(session::now())
        .bind(scope.server.as_str())
        .bind(id)
        .bind(rev)
        .execute(&self.tickets.0)
        .await?;
        if result.rows_affected() != 1 {
            return Ok(view::refresh(id));
        }
        self.notes(scope, &ticket, 0).await
    }
}
