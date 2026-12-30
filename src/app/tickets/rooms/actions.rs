use std::time::Duration;

use tokio::sync::oneshot;
use torero::ids::MatadorId;
use torero::{Context, Reply};

use super::super::{Desk, Intake, Prompt, editor, view};
use super::delivery::{self, Job, Outcome, Work};
use super::panel;
use super::store::{Request, Room, Rooms};
use crate::app::language::{Language, tr};
use crate::app::session::{self, Scope};
use crate::app::ui;

/// Retry of an interrupted overwrite is allowed only after the original write
/// can no longer be in flight. Exceeds the HTTP write timeout by design.
pub const RETRY_GRACE: i64 = 15;

impl Desk {
    pub async fn create_room(
        &self,
        scope: &Scope,
        intake: &Intake,
        nonce: &str,
        subject: &str,
        body: &str,
    ) -> sqlx::Result<Reply> {
        let template = self.tickets.template(scope).await?;
        if template.revision != intake.version {
            return Ok(session::stale());
        }
        let Some(config) = template.rooms.clone() else {
            return Ok(session::stale());
        };
        if !self.valid_room_config(scope, &config).await {
            return Ok(ui::note(
                tr(
                    "Channel setup incomplete",
                    "Configurazione dei canali incompleta",
                ),
                tr(
                    "Ask an administrator to check the ticket channel settings.",
                    "Chiedi a un amministratore di controllare le impostazioni dei canali ticket.",
                ),
            ));
        }
        let rooms = Rooms(self.tickets.0.clone());
        let Some(number) = rooms
            .reserve(
                scope,
                &Request {
                    id: nonce,
                    subject,
                    body,
                    topic: &intake.topic.label,
                },
                &config,
                intake.version,
            )
            .await?
        else {
            return Ok(match rooms.active(scope).await? {
                Some(room) => panel::active_notice(&self.settings, &room),
                None => view::conflict(),
            });
        };
        let (done, wait) = oneshot::channel();
        let job = Job {
            work: Work {
                scope: scope.clone(),
                ticket: nonce.to_owned(),
                number,
                config,
            },
            lang: Language::current(),
            done,
        };
        if !self.room_jobs.dispatch(job) {
            // The write was never dispatched, so no channel can exist: the
            // reservation is freed directly instead of stranding the requester.
            let _ = rooms.drop_reservation(scope, nonce).await;
            return Ok(view::conflict());
        }
        match tokio::time::timeout(Duration::from_secs(1), wait).await {
            Ok(Ok(Outcome::Created(channel))) => {
                if let Some(mut room) = rooms.find(scope, nonce).await? {
                    room.channel = Some(channel);
                    return Ok(panel::active_notice(&self.settings, &room));
                }
                Ok(panel::active_notice_pending())
            }
            _ => Ok(panel::active_notice_pending()),
        }
    }

    /// Channel-bound access check shared by every in-channel operation.
    pub async fn bound_room(
        &self,
        scope: &Scope,
        id: &str,
        revision: &str,
    ) -> sqlx::Result<Option<(Room, bool)>> {
        let rooms = Rooms(self.tickets.0.clone());
        let Some(room) = rooms.find(scope, id).await? else {
            return Ok(None);
        };
        if room.channel.as_deref() != Some(scope.channel.as_str())
            || revision.parse::<i64>().ok() != Some(room.revision)
        {
            return Ok(None);
        }
        let staff = self.room_staff(scope, &room).await;
        Ok(Some((room, staff)))
    }

    /// The in-channel panel is rebuilt after every confirmed change.
    pub async fn refresh_panel(&self, scope: &Scope, room: &Room) {
        let rooms = Rooms(self.tickets.0.clone());
        if let Ok(Some(current)) = rooms.find(scope, &room.id).await {
            let (Some(channel), Some(panel)) = (&current.channel, &current.panel) else {
                return;
            };
            let channel = MatadorId::parse(channel);
            let panel = MatadorId::parse(panel);
            if let (Ok(channel), Ok(panel)) = (channel, panel) {
                let payload = panel::panel(&self.settings, &current);
                let _ = self
                    .client
                    .channel(&channel)
                    .edit_message(&panel, &payload)
                    .await;
            }
        }
    }

    pub async fn room_action(
        &self,
        ctx: &Context,
        scope: &Scope,
        args: &[&str],
    ) -> sqlx::Result<Reply> {
        use torero::events::InteractionKind;
        let kind = ctx.kind();
        // Menus are only valid for the paginated queue paging is button-driven;
        // the saved-answer picker is the single room menu.
        if let ["queue", state, page] = args {
            if kind != Some(InteractionKind::Button) {
                return Ok(session::stale());
            }
            return self.queue_page(scope, state, page).await;
        }
        if let ["answerpick", id, revision] = args {
            if kind != Some(InteractionKind::Menu) {
                return Ok(session::stale());
            }
            return self.room_answer_pick(ctx, scope, id, revision).await;
        }
        if kind != Some(InteractionKind::Button) {
            return Ok(session::stale());
        }
        if let ["notespage", id, revision, page] = args {
            let Ok(page) = page.parse::<u32>() else {
                return Ok(session::stale());
            };
            let Some((room, staff)) = self.bound_room(scope, id, revision).await? else {
                return Ok(session::denied());
            };
            if !staff || room.requester == scope.person.as_str() {
                return Ok(session::denied());
            }
            return self.room_notes(scope, &room, page).await;
        }
        let [op, id, revision] = args else {
            return Ok(session::stale());
        };
        if *op == "abandon" {
            return self.room_abandon(ctx, scope, id, revision).await;
        }
        let Some((room, staff)) = self.bound_room(scope, id, revision).await? else {
            return Ok(session::denied());
        };
        let owner = room.requester == scope.person.as_str();
        let idle = room.pending.is_none();
        let assigned = room.assigned.as_deref() == Some(scope.person.as_str());
        match *op {
            "claim" if staff && !owner && idle && room.open() && room.assigned.is_none() => {
                self.room_assign(scope, &room, Some(scope.person.as_str()))
                    .await
            }
            "release" if staff && !owner && idle && room.open() && (assigned || scope.admin) => {
                self.room_assign(scope, &room, None).await
            }
            "manage" => Ok(if staff && !owner {
                self.room_manage_view(scope, &room)
            } else {
                session::denied()
            }),
            "close" if (owner || staff) && idle && room.open() => {
                self.room_close_form(ctx, scope, &room).await
            }
            "reopen"
                if staff
                    && !owner
                    && idle
                    && room.state == "closed"
                    && room.delete_after.is_none_or(|at| at > session::now()) =>
            {
                self.room_transition(scope, &room, "reopen", "open", None)
                    .await
            }
            "archive" if staff && !owner && idle && room.state == "closed" => {
                self.room_archive_confirm(ctx, scope, &room).await
            }
            "retry" if staff && !owner && room.pending.is_some() => {
                self.room_retry(scope, &room).await
            }
            "export" if staff && !owner => self.room_export(scope, id, revision).await,
            "delete" if scope.admin && !owner && idle => {
                self.room_delete_confirm(ctx, scope, &room).await
            }
            op @ ("priority" | "notes" | "transfer" | "addguest" | "removeguest" | "rename"
            | "noteadd" | "answer") => self.room_tool(ctx, scope, &room, staff, op).await,
            _ => Ok(session::denied()),
        }
    }

    async fn room_assign(
        &self,
        scope: &Scope,
        room: &Room,
        assignee: Option<&str>,
    ) -> sqlx::Result<Reply> {
        let rooms = Rooms(self.tickets.0.clone());
        if !rooms.assign(scope, room, assignee).await? {
            return Ok(session::stale());
        }
        self.settings.logbook.ticket(
            &scope.server,
            Some(&scope.person),
            room.number,
            if assignee.is_some() {
                crate::app::logbook::TicketEvent::Claimed
            } else {
                crate::app::logbook::TicketEvent::Released
            },
        );
        self.refresh_panel(scope, room).await;
        let text = if assignee.is_some() {
            tr("Ticket claimed.", "Ticket preso in carico.")
        } else {
            tr("Returned to the queue.", "Ticket rimesso in coda.")
        };
        Ok(ui::note(tr("Ticket updated", "Ticket aggiornato"), text))
    }

    async fn room_close_form(
        &self,
        ctx: &Context,
        scope: &Scope,
        room: &Room,
    ) -> sqlx::Result<Reply> {
        if !self
            .pending
            .offer(
                scope,
                ctx,
                Prompt::RoomClose(room.id.clone(), room.revision),
            )
            .await
        {
            return Ok(session::stale());
        }
        Ok(editor::form(
            ctx,
            tr("Close ticket", "Chiudi ticket"),
            &[("reason", tr("Reason (1–200)", "Motivo (1–200)"), false)],
        ))
    }

    async fn room_archive_confirm(
        &self,
        ctx: &Context,
        scope: &Scope,
        room: &Room,
    ) -> sqlx::Result<Reply> {
        if !self
            .pending
            .offer(
                scope,
                ctx,
                Prompt::RoomArchive(room.id.clone(), room.revision),
            )
            .await
        {
            return Ok(session::stale());
        }
        let nonce = ctx.interaction_id();
        Ok(ui::private(
            torero::components::Card::new()
                .title(tr("Archive ticket?", "Archiviare il ticket?"))
                .text(tr(
                    "The requester and guests lose access. The channel is kept.",
                    "Chi ha aperto il ticket e gli ospiti perdono accesso. Il canale resta.",
                )),
        )
        .with_button(ui::button(
            &format!("desk:confirm:{nonce}"),
            tr("Archive", "Archivia"),
        ))
        .with_button(ui::button(
            &format!("desk:cancel:{nonce}"),
            tr("Cancel", "Annulla"),
        )))
    }

    /// The automatic-removal decision for a confirmed transition. Arming
    /// requires the frozen ticket config to still match the current template
    /// exactly and the approving owner to still own the server; anything less
    /// leaves the channel indefinite. Reopening and manual archive always
    /// cancel the clock.
    async fn close_expiry(&self, scope: &Scope, room: &Room, target: &str) -> super::store::Expiry {
        use super::store::Expiry;
        if target != "closed" {
            return Expiry::Clear;
        }
        let Some(retention) = &room.config.retention else {
            return Expiry::Clear;
        };
        if retention.hours <= 0 {
            return Expiry::Clear;
        }
        let Ok(template) = self.tickets.template(scope).await else {
            return Expiry::Clear;
        };
        if template.rooms.as_ref() != Some(&room.config) {
            return Expiry::Clear;
        }
        let owner_ok = self
            .settings
            .admins
            .directory
            .server(&scope.server)
            .is_some_and(|server| server.owner_id() == Some(&retention.owner));
        if !owner_ok {
            return Expiry::Clear;
        }
        Expiry::Arm(retention.hours)
    }

    /// The write half of a transition: the reservation is already held at
    /// `reserved`. A failed overwrite is never reported as success; the retry
    /// control carries the reserved revision.
    async fn transition_write(
        &self,
        scope: &Scope,
        room: &Room,
        transition: &str,
        target: &str,
        reserved: i64,
    ) -> sqlx::Result<Reply> {
        let rooms = Rooms(self.tickets.0.clone());
        let Some(channel) = room
            .channel
            .as_deref()
            .and_then(|raw| MatadorId::parse(raw).ok())
        else {
            return Ok(session::stale());
        };
        let Some(rule) = delivery::member_rule(&room.requester, target) else {
            return Ok(session::stale());
        };
        let mut confirmed = self
            .client
            .channel(&channel)
            .set_overwrite(&rule)
            .await
            .is_ok();
        // Guests follow the same lifecycle rule. A close or archive is never
        // reported successful before every participant overwrite is confirmed.
        if confirmed {
            confirmed = self
                .transition_guests(scope, room, &channel, target)
                .await?;
        }
        if !confirmed {
            return Ok(ui::note(
                tr(
                    "Access change not confirmed",
                    "Cambio di accesso non confermato",
                ),
                tr(
                    "Check channel access. Staff can retry from /ticket.",
                    "Controlla gli accessi del canale. Lo staff può riprovare da /ticket.",
                ),
            )
            .with_button(ui::button(
                &format!("desk:room:retry:{}:{}", room.id, reserved),
                tr("Retry update", "Riprova aggiornamento"),
            )));
        }
        if !rooms
            .finish(
                scope,
                room,
                transition,
                target,
                reserved,
                self.close_expiry(scope, room, target).await,
            )
            .await?
        {
            return Ok(session::stale());
        }
        self.settings.logbook.ticket(
            &scope.server,
            Some(&scope.person),
            room.number,
            match target {
                "open" => crate::app::logbook::TicketEvent::Reopened,
                "closed" => crate::app::logbook::TicketEvent::Closed,
                _ => crate::app::logbook::TicketEvent::Archived,
            },
        );
        if target == "archived"
            && let Ok(Some(archived)) = rooms.find(scope, &room.id).await
        {
            // The optional archive entry is best-effort background work; the
            // archive itself is already confirmed and durable.
            let pool = self.tickets.0.clone();
            let settings = self.settings.clone();
            let client = self.client.clone();
            let scope = scope.clone();
            tokio::spawn(async move {
                super::archive::archive_entry(pool, settings, client, &scope, &archived).await;
            });
        }
        self.refresh_panel(scope, room).await;
        let text = match target {
            "open" => tr("Ticket reopened.", "Ticket riaperto."),
            "closed" => tr("Ticket closed.", "Ticket chiuso."),
            _ => tr("Ticket archived.", "Ticket archiviato."),
        };
        Ok(ui::note(tr("Ticket updated", "Ticket aggiornato"), text))
    }

    /// Start a close, reopen or archive. The persistent lock is taken first,
    /// with the close reason, before any channel write is attempted.
    pub async fn room_transition(
        &self,
        scope: &Scope,
        room: &Room,
        transition: &str,
        target: &str,
        reason: Option<&str>,
    ) -> sqlx::Result<Reply> {
        if transition == "reopen"
            && (!self.tickets.policy(scope).await?.0
                || crate::app::guard::frozen(&self.tickets.0, &scope.server).await?)
        {
            return Ok(view::conflict());
        }
        let rooms = Rooms(self.tickets.0.clone());
        let Some(reserved) = rooms.pend(scope, room, transition, reason).await? else {
            return Ok(if transition == "reopen" {
                view::conflict()
            } else {
                session::stale()
            });
        };
        self.transition_write(scope, room, transition, target, reserved)
            .await
    }

    /// Retry an interrupted overwrite. The reservation is refreshed through a
    /// strict compare-and-swap, so a retry cannot race the original write or
    /// another retry, and the stored close reason is preserved.
    async fn room_retry(&self, scope: &Scope, room: &Room) -> sqlx::Result<Reply> {
        let Some(pending) = room.pending.clone() else {
            return Ok(session::stale());
        };
        if pending.starts_with("add:") || pending.starts_with("remove:") {
            let staff = self.room_staff(scope, room).await;
            if let Some(reply) = self.guest_retry(scope, room, &pending, staff).await? {
                return Ok(reply);
            }
            return Ok(session::stale());
        }
        let target = match pending.as_str() {
            "close" => "closed",
            "reopen" => "open",
            "archive" => "archived",
            _ => return Ok(session::stale()),
        };
        if pending == "reopen"
            && (!self.tickets.policy(scope).await?.0
                || crate::app::guard::frozen(&self.tickets.0, &scope.server).await?)
        {
            return Ok(view::conflict());
        }
        let rooms = Rooms(self.tickets.0.clone());
        let Some(reserved) = rooms
            .retry_reserve(scope, room, &pending, RETRY_GRACE)
            .await?
        else {
            return Ok(ui::note(
                tr("Update still settling", "Aggiornamento in corso"),
                tr(
                    "Wait a few seconds before retrying, then check the channel.",
                    "Attendi qualche secondo prima di riprovare, poi controlla il canale.",
                ),
            ));
        };
        self.transition_write(scope, room, &pending, target, reserved)
            .await
    }

    async fn room_abandon(
        &self,
        ctx: &Context,
        scope: &Scope,
        id: &str,
        revision: &str,
    ) -> sqlx::Result<Reply> {
        if !scope.admin {
            return Ok(session::denied());
        }
        let rooms = Rooms(self.tickets.0.clone());
        let Some(room) = rooms.find(scope, id).await? else {
            return Ok(session::denied());
        };
        if revision.parse::<i64>().ok() != Some(room.revision)
            || !matches!(room.state.as_str(), "creating" | "uncertain")
            || room.updated + super::GRACE > session::now()
        {
            return Ok(session::stale());
        }
        if !self
            .pending
            .offer(
                scope,
                ctx,
                Prompt::RoomAbandon(room.id.clone(), room.revision),
            )
            .await
        {
            return Ok(session::stale());
        }
        let nonce = ctx.interaction_id();
        Ok(ui::private(
            torero::components::Card::new()
                .title(tr("Abandon reservation?", "Abbandonare la prenotazione?"))
                .text(tr(
                    "Check the server first. This frees the slot without creating or adopting any channel.",
                    "Verifica prima il server. Libera il posto senza creare o adottare alcun canale.",
                )),
        )
        .with_button(ui::button(
            &format!("desk:confirm:{nonce}"),
            tr("Abandon", "Abbandona"),
        ))
        .with_button(ui::button(
            &format!("desk:cancel:{nonce}"),
            tr("Cancel", "Annulla"),
        )))
    }

    /// Form step of close: reads the reason, re-verifies access and asks for
    /// explicit confirmation before the access change is attempted.
    pub async fn room_close_reason(
        &self,
        ctx: &Context,
        scope: &Scope,
        id: &str,
        revision: i64,
    ) -> sqlx::Result<Reply> {
        let Some(reason) = session::input(ctx, "reason", 200) else {
            return Ok(view::invalid());
        };
        let Some((room, staff)) = self.bound_room(scope, id, &revision.to_string()).await? else {
            return Ok(session::denied());
        };
        let owner = room.requester == scope.person.as_str();
        if !(owner || staff) || !room.open() || room.pending.is_some() {
            return Ok(session::denied());
        }
        if !self
            .pending
            .offer(
                scope,
                ctx,
                Prompt::RoomClosing(room.id.clone(), room.revision, reason.to_owned()),
            )
            .await
        {
            return Ok(session::stale());
        }
        let nonce = ctx.interaction_id();
        let mut card = torero::components::Card::new()
            .title(tr("Close ticket?", "Chiudere il ticket?"))
            .text(tr(
                "The conversation becomes read-only for the requester.",
                "La conversazione diventa di sola lettura per chi l'ha aperta.",
            ))
            .field(tr("Reason", "Motivo"), session::display(reason));
        if let Some(retention) = room.config.retention.clone()
            && matches!(
                self.close_expiry(scope, &room, "closed").await,
                super::store::Expiry::Arm(_)
            )
        {
            card = card.field(
                tr("Automatic removal", "Rimozione automatica"),
                format!(
                    "{} · {}",
                    match retention.hours {
                        1 => tr("1 hour after closing", "1 ora dopo la chiusura"),
                        24 => tr("1 day after closing", "1 giorno dopo la chiusura"),
                        168 => tr("7 days after closing", "7 giorni dopo la chiusura"),
                        _ => tr("After closing", "Dopo la chiusura"),
                    },
                    tr(
                        "Text only; attachments are lost.",
                        "Solo testo; gli allegati vanno persi.",
                    ),
                ),
            );
        }
        Ok(ui::private(card)
            .with_button(ui::button(
                &format!("desk:confirm:{nonce}"),
                tr("Close", "Chiudi"),
            ))
            .with_button(ui::button(
                &format!("desk:cancel:{nonce}"),
                tr("Cancel", "Annulla"),
            )))
    }

    /// Confirmed close or archive, re-checked against the channel binding,
    /// actor and state before the transition runs.
    pub async fn room_confirmed(
        &self,
        scope: &Scope,
        id: &str,
        revision: i64,
        transition: &str,
        target: &str,
        reason: Option<&str>,
    ) -> sqlx::Result<Reply> {
        let Some((room, staff)) = self.bound_room(scope, id, &revision.to_string()).await? else {
            return Ok(session::denied());
        };
        let owner = room.requester == scope.person.as_str();
        let allowed = match transition {
            "close" => (owner || staff) && room.open() && room.pending.is_none(),
            "archive" => staff && !owner && room.state == "closed" && room.pending.is_none(),
            _ => false,
        };
        if !allowed {
            return Ok(session::denied());
        }
        self.room_transition(scope, &room, transition, target, reason)
            .await
    }

    /// A cancelled close, archive or abandon returns to the live controls of
    /// the ticket rather than a stale screen.
    pub async fn room_cancel(&self, scope: &Scope, id: &str) -> sqlx::Result<Reply> {
        let rooms = Rooms(self.tickets.0.clone());
        let Some(room) = rooms.find(scope, id).await? else {
            return Ok(session::stale());
        };
        let staff = self.room_staff(scope, &room).await;
        Ok(panel::controls(&self.settings, &room, staff))
    }

    /// Abandon a stale reservation after manual verification. Never creates or
    /// adopts a channel; it only frees the requester's slot.
    pub async fn room_abandoned(
        &self,
        scope: &Scope,
        id: &str,
        revision: i64,
    ) -> sqlx::Result<Reply> {
        if !scope.admin {
            return Ok(session::denied());
        }
        let rooms = Rooms(self.tickets.0.clone());
        let Some(room) = rooms.find(scope, id).await? else {
            return Ok(session::denied());
        };
        if room.revision != revision
            || !matches!(room.state.as_str(), "creating" | "uncertain")
            || room.updated + super::GRACE > session::now()
        {
            return Ok(session::stale());
        }
        if !rooms.abandon(scope, &room).await? {
            return Ok(session::stale());
        }
        Ok(ui::note(
            tr("Reservation abandoned", "Prenotazione abbandonata"),
            tr(
                "The requester can open a new ticket. No channel was created or adopted.",
                "Chi ha fatto la richiesta può aprire un nuovo ticket. Nessun canale è stato creato o adottato.",
            ),
        ))
    }
}
