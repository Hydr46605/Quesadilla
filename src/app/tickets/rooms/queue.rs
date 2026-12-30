use torero::Reply;
use torero::components::Card;

use super::super::Desk;
use super::panel;
use super::store::Rooms;
use super::{GRACE, Room};
use crate::app::language::tr;
use crate::app::session::{self, Scope};
use crate::app::ui;

impl Desk {
    /// Fresh member roles of the viewer, fetched live from Matador. Never
    /// cached; a failed lookup means no roles, which fails closed.
    pub async fn fresh_roles(&self, scope: &Scope) -> Vec<String> {
        if scope.admin {
            return Vec::new();
        }
        match self
            .client
            .server(&scope.server)
            .member(scope.person.clone())
            .roles()
            .await
        {
            Ok(list) => list.iter().map(|id| id.as_str().to_owned()).collect(),
            Err(_) => Vec::new(),
        }
    }

    /// The staff roles of in-use rows the viewer may actually see, intersected
    /// with the already-fetched member roles. Admins are unscoped.
    async fn visible_roles(
        &self,
        scope: &Scope,
        state: &str,
        held: &[String],
    ) -> sqlx::Result<Option<Vec<String>>> {
        if scope.admin {
            return Ok(None);
        }
        let rooms = Rooms(self.tickets.0.clone());
        let in_use = rooms.staff_roles_in_use(scope, state).await?;
        Ok(Some(
            in_use
                .into_iter()
                .filter(|role| held.contains(role))
                .collect(),
        ))
    }

    /// Frozen staff roles this server uses, from the configuration and rows.
    async fn staff_roles_in_scope(&self, scope: &Scope) -> Vec<String> {
        let rooms = Rooms(self.tickets.0.clone());
        let mut roles = Vec::new();
        for state in ["open", "closed", "archived"] {
            if let Ok(mut found) = rooms.staff_roles_in_use(scope, state).await {
                roles.append(&mut found);
            }
        }
        if let Ok(template) = self.tickets.template(scope).await
            && let Some(config) = &template.rooms
        {
            roles.push(config.staff.as_str().to_owned());
        }
        roles
    }

    /// Whether the viewer is staff for any channel ticket.
    pub async fn room_queue_staff(&self, scope: &Scope) -> bool {
        if scope.admin {
            return true;
        }
        let held = self.fresh_roles(scope).await;
        self.staff_roles_in_scope(scope)
            .await
            .iter()
            .any(|role| held.contains(role))
    }

    async fn room_queue(
        &self,
        scope: &Scope,
        state: &str,
        page: &str,
        roles: Option<&[String]>,
    ) -> sqlx::Result<Reply> {
        let Ok(page) = page.parse::<u32>() else {
            return Ok(session::stale());
        };
        if !matches!(state, "open" | "closed" | "archived") {
            return Ok(session::denied());
        }
        let rooms = Rooms(self.tickets.0.clone());
        let rows = rooms.list(scope, state, page, roles).await?;
        let title = match state {
            "open" => tr("Open channel tickets", "Ticket nei canali aperti"),
            "closed" => tr("Closed channel tickets", "Ticket nei canali chiusi"),
            _ => tr("Archived channel tickets", "Ticket nei canali archiviati"),
        };
        let art = match state {
            "closed" => self.settings.ticket_closed_scene(),
            "archived" => self.settings.ticket_archive_scene(),
            _ => self.settings.ticket_open_scene(),
        };
        let head = ui::illustrated(
            Card::new().title(title).text(tr(
                "Open a ticket channel to act on it.",
                "Apri il canale del ticket per intervenire.",
            )),
            art,
        )
        .expect("validated ticket artwork");
        let mut reply = ui::private(head);
        for room in rows.iter().take(5) {
            reply = reply.with_card(
                Card::new()
                    .title(format!(
                        "#{} {}",
                        room.number,
                        session::display(&room.subject)
                    ))
                    .text(format!(
                        "{} · {} · {}",
                        panel::reference(room),
                        super::tools::priority_label(room.priority),
                        session::age(room.updated)
                    ))
                    .footer(format!("ID {}", room.requester)),
            );
        }
        if rows.is_empty() {
            reply = reply.with_card(
                Card::new()
                    .title(tr("Ticket", "Ticket"))
                    .text(tr("No requests here.", "Nessuna richiesta qui.")),
            );
        }
        for (state, label) in [
            ("open", tr("Open", "Aperti")),
            ("closed", tr("Closed", "Chiusi")),
            ("archived", tr("Archived", "Archiviati")),
        ] {
            reply = reply.with_button(ui::button(&format!("desk:room:queue:{state}:0"), label));
        }
        if page > 0 {
            reply = reply.with_button(ui::button(
                &format!("desk:room:queue:{state}:{}", page - 1),
                tr("Previous", "Precedente"),
            ));
        }
        if rows.len() > 5 {
            reply = reply.with_button(ui::button(
                &format!("desk:room:queue:{state}:{}", page + 1),
                tr("Next", "Successiva"),
            ));
        }
        if scope.admin {
            let stale = rooms.stale(scope, GRACE).await?;
            for room in stale {
                reply = reply.with_button(ui::button(
                    &format!("desk:room:abandon:{}:{}", room.id, room.revision),
                    &format!("{} #{}", tr("Abandon", "Abbandona"), room.number),
                ));
            }
        }
        Ok(reply)
    }

    /// One staff queue page. Member roles are fetched exactly once here; a
    /// staff viewer with no visible rows gets an empty page, not a refusal.
    pub async fn queue_page(&self, scope: &Scope, state: &str, page: &str) -> sqlx::Result<Reply> {
        let held = self.fresh_roles(scope).await;
        if !scope.admin
            && !self
                .staff_roles_in_scope(scope)
                .await
                .iter()
                .any(|role| held.contains(role))
        {
            return Ok(session::denied());
        }
        let roles = self.visible_roles(scope, state, &held).await?;
        self.room_queue(scope, state, page, roles.as_deref()).await
    }

    /// `/ticket` home: in-channel recovery, else the legacy list enriched with
    /// the requester's active channel and the staff room queue.
    pub async fn home(&self, scope: &Scope, staff: bool) -> sqlx::Result<Reply> {
        let rooms = Rooms(self.tickets.0.clone());
        if let Some(room) = rooms.find_channel(scope, scope.channel.as_str()).await? {
            let room_staff = self.room_staff(scope, &room).await;
            return Ok(panel::recovery(&self.settings, scope, &room, room_staff));
        }
        let mut reply = self.list(scope, staff, "mine", false, 0).await?;
        if let Some(active) = rooms.active(scope).await? {
            // The title reflects the real state: a creating or uncertain
            // reservation is never presented as an open channel.
            let title = if active.state == "open" {
                tr("Your open channel", "Il tuo canale aperto")
            } else {
                tr("Your channel request", "La tua richiesta di canale")
            };
            let mut card = Card::new()
                .title(title)
                .text(format!(
                    "#{} {} · {}",
                    active.number,
                    session::display(&active.subject),
                    panel::reference(&active),
                ))
                .footer(format!("ID {}", active.id));
            if active.state != "open" {
                card = card.field(
                    tr("Status", "Stato"),
                    tr(
                        "Being prepared or needs a check; do not open another request.",
                        "In preparazione o da verificare; non aprire un'altra richiesta.",
                    ),
                );
            }
            reply = reply.with_card(card);
        }
        let configured = self
            .tickets
            .template(scope)
            .await
            .map(|template| template.rooms.is_some())
            .unwrap_or(false);
        let existing = rooms.any_rows(scope).await.unwrap_or(false);
        if (configured || existing) && self.room_queue_staff(scope).await {
            reply = reply.with_button(ui::button(
                "desk:room:queue:open:0",
                tr("Channel tickets", "Ticket nei canali"),
            ));
        }
        Ok(reply)
    }

    /// Live staff evidence: an administrator, or a fresh member lookup carrying
    /// the frozen staff role. Never cached, never a legacy template operator.
    pub async fn room_staff(&self, scope: &Scope, room: &Room) -> bool {
        if scope.admin {
            return true;
        }
        self.fresh_roles(scope)
            .await
            .iter()
            .any(|role| role == &room.staff_role)
    }
}
