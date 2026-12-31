use torero::components::Card;
use torero::ids::MatadorId;
use torero::{Context, Reply};

use super::super::{Desk, Prompt, editor, view};
use super::delivery;
use super::store::{Room, Rooms};
use super::valid_prefix;
use crate::app::language::tr;
use crate::app::session::{self, Scope};
use crate::app::ui;

/// Staff tools offered on the private Manage view. Copyable and comparable so
/// prompts and confirmations can carry the exact operation being bound.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    Transfer,
    Add,
    Remove,
    Rename,
    Note,
}

impl Tool {
    pub fn key(self) -> &'static str {
        match self {
            Self::Transfer => "transfer",
            Self::Add => "add",
            Self::Remove => "remove",
            Self::Rename => "rename",
            Self::Note => "note",
        }
    }
}

/// Guests follow the same lifecycle access rule as the requester.
fn guest_rule(person: &str, state: &str) -> Option<torero::resources::Overwrite> {
    delivery::member_rule(person, state)
}

pub fn priority_label(priority: i64) -> &'static str {
    match priority {
        1 => tr("High", "Alta"),
        2 => tr("Urgent", "Urgente"),
        _ => tr("Normal", "Normale"),
    }
}

/// Durable export/archive status surfaced in Manage and /ticket, including
/// interrupted work needing manual verification. Never a retry offer.
pub fn export_status(room: &Room) -> Option<String> {
    if room.pending.is_none()
        && let Some(receipt) = &room.exported
    {
        let destination = room.export_destination.as_deref().unwrap_or_default();
        return Some(format!(
            "{} · <#{destination}> · `{receipt}`",
            tr("Transcript exported", "Trascrizione esportata"),
        ));
    }
    match room.pending.as_deref() {
        Some("export") => Some(
            tr(
                "Export interrupted or in progress: verify the archive destination manually before any further action.",
                "Esportazione interrotta o in corso: verifica manualmente la destinazione prima di qualsiasi altra azione.",
            )
            .to_owned(),
        ),
        Some("delete") => Some(
            tr(
                "Deletion outcome unknown: verify the source channel manually. The transcript is safe in the archive.",
                "Esito dell'eliminazione sconosciuto: verifica manualmente il canale di origine. La trascrizione è al sicuro nell'archivio.",
            )
            .to_owned(),
        ),
        _ => match room.archive_channel.as_deref() {
            Some("pending") => Some(
                tr(
                    "Archive entry creation was not confirmed. Check the archive category manually; it is never retried automatically.",
                    "La creazione della copia archivio non è stata confermata. Controlla manualmente la categoria archivio; non viene mai ripetuta automaticamente.",
                )
                .to_owned(),
            ),
            Some(entry) if entry.chars().all(|c| c.is_ascii_digit()) => Some(format!(
                "{} · <#{entry}>",
                tr("Archive entry", "Copia archivio"),
            )),
            _ => None,
        },
    }
}

impl Desk {
    /// Whether the actor may change permissions or rename: the assigned staff
    /// member or an administrator, never the requester.
    fn permits(&self, scope: &Scope, room: &Room, staff: bool) -> bool {
        staff
            && room.requester != scope.person.as_str()
            && (scope.admin || room.assigned.as_deref() == Some(scope.person.as_str()))
    }

    /// Parse a person reference typed in a form. Strictly numeric Matador ids.
    fn person_input(ctx: &Context) -> Option<MatadorId> {
        let raw = session::input(ctx, "person", 32)?.trim();
        MatadorId::parse(raw).ok()
    }

    /// Fresh role evidence for a person, live from Matador. None when the
    /// evidence cannot be established; every caller treats that as a denial.
    async fn holds_role(&self, scope: &Scope, person: &MatadorId, role: &str) -> Option<bool> {
        self.client
            .server(&scope.server)
            .member(person.clone())
            .roles()
            .await
            .ok()
            .map(|roles| roles.iter().any(|id| id.as_str() == role))
    }

    /// Route and guards shared by every tool button. `personal` tools (claim
    /// level) need any staff; permission-changing tools need permits().
    pub async fn room_tool(
        &self,
        ctx: &Context,
        scope: &Scope,
        room: &Room,
        staff: bool,
        op: &str,
    ) -> sqlx::Result<Reply> {
        let owner = room.requester == scope.person.as_str();
        let idle = room.pending.is_none();
        if !staff || owner || !idle {
            return Ok(session::denied());
        }
        // Notes stay useful after close and archive; every other tool
        // requires the open state.
        let notes = matches!(op, "notes" | "noteadd");
        let state_ok = if notes {
            matches!(room.state.as_str(), "open" | "closed" | "archived")
        } else {
            room.open()
        };
        if !state_ok {
            return Ok(session::denied());
        }
        match op {
            "priority" => {
                let next = (room.priority + 1) % 3;
                let rooms = Rooms(self.tickets.0.clone());
                if !rooms.set_priority(scope, room, next).await? {
                    return Ok(session::stale());
                }
                self.refresh_panel(scope, room).await;
                Ok(ui::note(
                    tr("Priority updated", "Priorità aggiornata"),
                    &format!("{}: {}", tr("Priority", "Priorità"), priority_label(next)),
                ))
            }
            "notes" => self.room_notes(scope, room, 0).await,
            "transfer" | "addguest" | "removeguest" | "rename" | "noteadd" => {
                let tool = match op {
                    "transfer" => Tool::Transfer,
                    "addguest" => Tool::Add,
                    "removeguest" => Tool::Remove,
                    "rename" => Tool::Rename,
                    _ => Tool::Note,
                };
                if tool != Tool::Note && !self.permits(scope, room, staff) {
                    return Ok(session::denied());
                }
                self.room_tool_form(ctx, scope, room, tool).await
            }
            "answer" => self.room_answers(scope, room).await,
            _ => Ok(session::denied()),
        }
    }

    async fn room_tool_form(
        &self,
        ctx: &Context,
        scope: &Scope,
        room: &Room,
        tool: Tool,
    ) -> sqlx::Result<Reply> {
        if !self
            .pending
            .offer(
                scope,
                ctx,
                Prompt::RoomTool(room.id.clone(), room.revision, tool),
            )
            .await
        {
            return Ok(session::stale());
        }
        let (title, field) = match tool {
            Tool::Transfer => (
                tr("Transfer ticket", "Trasferisci ticket"),
                (
                    "person",
                    tr("Staff member ID", "ID del membro dello staff"),
                    false,
                ),
            ),
            Tool::Add => (
                tr("Invite participant", "Invita un partecipante"),
                ("person", tr("Member ID", "ID del membro"), false),
            ),
            Tool::Remove => (
                tr("Remove participant", "Rimuovi un partecipante"),
                ("person", tr("Member ID", "ID del membro"), false),
            ),
            Tool::Rename => (
                tr("Rename channel", "Rinomina il canale"),
                (
                    "slug",
                    tr(
                        "2–16 lowercase letters, digits or hyphens",
                        "2–16 lettere minuscole, cifre o trattini",
                    ),
                    false,
                ),
            ),
            Tool::Note => (
                tr("Internal note", "Nota interna"),
                ("note", tr("Note (1–400)", "Nota (1–400)"), false),
            ),
        };
        Ok(editor::form(ctx, title, &[field]))
    }

    /// Form input step of a tool. Notes apply immediately; transfer, guest
    /// changes and renames review the target and ask for confirmation, except
    /// rename which is idempotent and applies directly.
    pub async fn room_tool_input(
        &self,
        ctx: &Context,
        scope: &Scope,
        id: &str,
        revision: i64,
        tool: Tool,
    ) -> sqlx::Result<Reply> {
        let Some((room, staff)) = self.bound_room(scope, id, &revision.to_string()).await? else {
            return Ok(session::denied());
        };
        let owner = room.requester == scope.person.as_str();
        if !staff || owner || !room.open() || room.pending.is_some() {
            return Ok(session::denied());
        }
        if tool != Tool::Note && !self.permits(scope, &room, staff) {
            return Ok(session::denied());
        }
        match tool {
            Tool::Note => {
                let Some(note) = session::input(ctx, "note", 400) else {
                    return Ok(view::invalid());
                };
                let rooms = Rooms(self.tickets.0.clone());
                let note_id = ctx.interaction_id().as_str().to_owned();
                rooms
                    .add_note(scope, &room, &note_id, scope.person.as_str(), note)
                    .await?;
                Ok(ui::note(
                    tr("Note saved", "Nota salvata"),
                    tr(
                        "Internal notes stay visible to staff only.",
                        "Le note interne restano visibili solo allo staff.",
                    ),
                ))
            }
            Tool::Rename => {
                let valid = session::input(ctx, "slug", 32)
                    .filter(|slug| valid_prefix(slug))
                    .map(str::to_owned);
                let Some(slug) = valid else {
                    return Ok(ui::note(
                        tr("Invalid name", "Nome non valido"),
                        tr(
                            "2–16 lowercase letters, digits or hyphens.",
                            "2–16 lettere minuscole, cifre o trattini.",
                        ),
                    ));
                };
                let Some(channel) = room
                    .channel
                    .as_deref()
                    .and_then(|raw| MatadorId::parse(raw).ok())
                else {
                    return Ok(session::stale());
                };
                if self.client.channel(&channel).rename(&slug).await.is_err() {
                    return Ok(ui::note(
                        tr("Rename not confirmed", "Rinomina non confermata"),
                        tr(
                            "The channel was not renamed. Check the channel and try again.",
                            "Il canale non è stato rinominato. Controlla il canale e riprova.",
                        ),
                    ));
                }
                Ok(ui::note(
                    tr("Channel renamed", "Canale rinominato"),
                    &format!("`{}`", session::display(&slug)),
                ))
            }
            Tool::Transfer | Tool::Add | Tool::Remove => {
                let Some(person) = Self::person_input(ctx) else {
                    return Ok(view::invalid());
                };
                let issue = self.check_target(scope, &room, tool, &person).await;
                if let Some(issue) = issue {
                    return Ok(ui::note(
                        tr("Invalid target", "Destinatario non valido"),
                        issue,
                    ));
                }
                if !self
                    .pending
                    .offer(
                        scope,
                        ctx,
                        Prompt::RoomToolConfirm(
                            room.id.clone(),
                            room.revision,
                            tool,
                            person.as_str().to_owned(),
                        ),
                    )
                    .await
                {
                    return Ok(session::stale());
                }
                let nonce = ctx.interaction_id();
                let text = match tool {
                    Tool::Transfer => tr(
                        "The assignee changes. The new staff member must hold the staff role.",
                        "L'assegnazione cambia. Il nuovo membro deve avere il ruolo staff.",
                    ),
                    Tool::Add => tr(
                        "The participant gains access to this channel, including its history.",
                        "Il partecipante ottiene accesso a questo canale, cronologia inclusa.",
                    ),
                    _ => tr(
                        "The participant loses access to this channel.",
                        "Il partecipante perde accesso a questo canale.",
                    ),
                };
                Ok(ui::private(
                    Card::new()
                        .title(tr("Confirm staff action", "Confermare l'azione?"))
                        .text(text)
                        .field(tr("Member", "Membro"), person.as_str()),
                )
                .with_button(ui::button(
                    &format!("desk:confirm:{nonce}"),
                    tr("Confirm", "Conferma"),
                ))
                .with_button(ui::button(
                    &format!("desk:cancel:{nonce}"),
                    tr("Cancel", "Annulla"),
                )))
            }
        }
    }

    /// Validate a transfer or guest target. Never the requester, the bot,
    /// the server or the frozen staff role itself, or a member of the staff
    /// role for guests; transfers require the staff role. Hidden evidence
    /// denies rather than permits. Removals only target recorded guests and
    /// additions only non-guests, so no arbitrary overwrite can be touched.
    async fn check_target(
        &self,
        scope: &Scope,
        room: &Room,
        tool: Tool,
        person: &MatadorId,
    ) -> Option<&'static str> {
        if person.as_str() == room.requester {
            return Some(tr(
                "The requester cannot be a target.",
                "Chi ha aperto il ticket non può essere il destinatario.",
            ));
        }
        if person.as_str() == scope.server.as_str() || person.as_str() == room.staff_role {
            return Some(tr(
                "Server and role IDs cannot be participants.",
                "Gli ID del server e dei ruoli non possono essere partecipanti.",
            ));
        }
        let Some(bot) = self.settings.admins.directory.bot_id() else {
            return Some(tr(
                "The bot identity cannot be verified right now.",
                "L'identità del bot non può essere verificata al momento.",
            ));
        };
        if person == &bot {
            return Some(tr(
                "The bot cannot be a target.",
                "Il bot non può essere il destinatario.",
            ));
        }
        let Some(holder) = self.holds_role(scope, person, &room.staff_role).await else {
            return Some(tr(
                "Membership cannot be verified right now.",
                "L'appartenenza non può essere verificata al momento.",
            ));
        };
        match tool {
            Tool::Transfer if !holder => {
                return Some(tr(
                    "The new assignee must hold the frozen staff role.",
                    "Il nuovo assegnatario deve avere il ruolo staff del ticket.",
                ));
            }
            Tool::Add | Tool::Remove if holder => {
                return Some(tr(
                    "Staff members already have access through their role.",
                    "I membri dello staff hanno già accesso tramite il ruolo.",
                ));
            }
            _ => {}
        }
        if matches!(tool, Tool::Add | Tool::Remove) {
            let Ok(guests) = Rooms(self.tickets.0.clone()).guests(scope, room).await else {
                return Some(tr(
                    "Participants cannot be verified right now.",
                    "I partecipanti non possono essere verificati al momento.",
                ));
            };
            let listed = guests.iter().any(|guest| guest == person.as_str());
            if tool == Tool::Add && listed {
                return Some(tr(
                    "This member is already a participant.",
                    "Questo membro è già un partecipante.",
                ));
            }
            if tool == Tool::Remove && !listed {
                return Some(tr(
                    "Only recorded participants can be removed.",
                    "Solo i partecipanti registrati possono essere rimossi.",
                ));
            }
        }
        None
    }

    /// Confirmed transfer, guest invitation or removal, re-validated against
    /// the fresh binding before any write.
    pub async fn room_tool_confirmed(
        &self,
        scope: &Scope,
        id: &str,
        revision: i64,
        tool: Tool,
        person: &str,
    ) -> sqlx::Result<Reply> {
        let Some((room, staff)) = self.bound_room(scope, id, &revision.to_string()).await? else {
            return Ok(session::denied());
        };
        let owner = room.requester == scope.person.as_str();
        if !staff || owner || !room.open() || room.pending.is_some() {
            return Ok(session::denied());
        }
        if !self.permits(scope, &room, staff) {
            return Ok(session::denied());
        }
        let Ok(person_id) = MatadorId::parse(person) else {
            return Ok(session::stale());
        };
        if self
            .check_target(scope, &room, tool, &person_id)
            .await
            .is_some()
        {
            return Ok(session::denied());
        }
        match tool {
            Tool::Transfer => {
                let rooms = Rooms(self.tickets.0.clone());
                if !rooms.assign(scope, &room, Some(person)).await? {
                    return Ok(session::stale());
                }
                self.refresh_panel(scope, &room).await;
                Ok(ui::note(
                    tr("Ticket transferred", "Ticket trasferito"),
                    tr(
                        "The new assignee now handles this ticket.",
                        "Il nuovo assegnatario gestisce ora questo ticket.",
                    ),
                ))
            }
            Tool::Add | Tool::Remove => self.guest_change(scope, &room, tool, person, None).await,
            _ => Ok(session::stale()),
        }
    }

    /// Permission write for one guest under the persistent lock. The guests
    /// table is updated only after the overwrite is confirmed; retries reuse
    /// the same compare-and-swap reservation.
    async fn guest_change(
        &self,
        scope: &Scope,
        room: &Room,
        tool: Tool,
        person: &str,
        reserved: Option<i64>,
    ) -> sqlx::Result<Reply> {
        let rooms = Rooms(self.tickets.0.clone());
        if tool == Tool::Add {
            let guests = rooms.guests(scope, room).await?;
            if guests.len() >= 5 && !guests.iter().any(|g| g == person) {
                return Ok(ui::note(
                    tr(
                        "Participant limit reached",
                        "Limite di partecipanti raggiunto",
                    ),
                    tr(
                        "At most five participants can be invited to a ticket channel.",
                        "Si possono invitare al massimo cinque partecipanti in un canale ticket.",
                    ),
                ));
            }
        }
        let transition = format!("{}:{person}", tool.key());
        let reserved = match reserved {
            Some(reserved) => reserved,
            None => {
                let Some(reserved) = rooms.pend(scope, room, &transition, None).await? else {
                    return Ok(session::stale());
                };
                reserved
            }
        };
        let Some(channel) = room
            .channel
            .as_deref()
            .and_then(|raw| MatadorId::parse(raw).ok())
        else {
            return Ok(session::stale());
        };
        let write = if tool == Tool::Add {
            let Some(rule) = guest_rule(person, &room.state) else {
                return Ok(session::stale());
            };
            self.client
                .channel(&channel)
                .set_overwrite(&rule)
                .await
                .is_ok()
        } else {
            let Ok(target) = MatadorId::parse(person) else {
                return Ok(session::stale());
            };
            self.client
                .channel(&channel)
                .delete_overwrite(&target)
                .await
                .is_ok()
        };
        if !write {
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
            .guest_finish(
                scope,
                room,
                &transition,
                reserved,
                &super::store::GuestChange {
                    person,
                    author: scope.person.as_str(),
                    adding: tool == Tool::Add,
                },
            )
            .await?
        {
            return Ok(session::stale());
        }
        self.refresh_panel(scope, room).await;
        let text = if tool == Tool::Add {
            tr("Participant invited.", "Partecipante invitato.")
        } else {
            tr("Participant removed.", "Partecipante rimosso.")
        };
        Ok(ui::note(
            tr("Participants updated", "Partecipanti aggiornati"),
            text,
        ))
    }

    /// Retry an interrupted guest overwrite. The pending lock carries
    /// `add:<person>` or `remove:<person>`; the write is idempotent. The
    /// actor and the target are re-validated against fresh evidence before
    /// any write, exactly like the first attempt.
    pub async fn guest_retry(
        &self,
        scope: &Scope,
        room: &Room,
        pending: &str,
        staff: bool,
    ) -> sqlx::Result<Option<Reply>> {
        if !self.permits(scope, room, staff) {
            return Ok(Some(session::denied()));
        }
        let Some((key, person)) = pending.split_once(':') else {
            return Ok(None);
        };
        let tool = match key {
            "add" => Tool::Add,
            "remove" => Tool::Remove,
            _ => return Ok(None),
        };
        // The retry rewrites the same access change, so the guest-state
        // requirement mirrors the completed outcome instead of the start:
        // an add retry needs a not-yet-registered or already-registered
        // participant, a remove retry one still or already removed. Only the
        // staff-role and identity checks re-apply strictly.
        let Ok(person_id) = MatadorId::parse(person) else {
            return Ok(None);
        };
        let Some(bot) = self.settings.admins.directory.bot_id() else {
            return Ok(Some(session::denied()));
        };
        if person == room.requester
            || person_id == bot
            || person == scope.server.as_str()
            || person == room.staff_role
        {
            return Ok(Some(session::denied()));
        }
        let Some(holder) = self.holds_role(scope, &person_id, &room.staff_role).await else {
            return Ok(Some(session::denied()));
        };
        if holder {
            return Ok(Some(session::denied()));
        }
        let rooms = Rooms(self.tickets.0.clone());
        let Some(reserved) = rooms
            .retry_reserve(scope, room, pending, super::actions::RETRY_GRACE)
            .await?
        else {
            return Ok(Some(ui::note(
                tr("Update still settling", "Aggiornamento in corso"),
                tr(
                    "Wait a few seconds before retrying, then check the channel.",
                    "Attendi qualche secondo prima di riprovare, poi controlla il canale.",
                ),
            )));
        };
        Ok(Some(
            self.guest_change(scope, room, tool, person, Some(reserved))
                .await?,
        ))
    }

    /// Paged, staff-only view of internal notes. Never posted in the channel.
    pub async fn room_notes(&self, scope: &Scope, room: &Room, page: u32) -> sqlx::Result<Reply> {
        let rooms = Rooms(self.tickets.0.clone());
        let rows = rooms.notes(scope, room, page).await?;
        let mut card = Card::new()
            .title(tr("Internal notes", "Note interne"))
            .text(tr(
                "Staff only. Notes are never posted in the ticket channel.",
                "Solo per lo staff. Le note non vengono mai pubblicate nel canale ticket.",
            ));
        if rows.is_empty() {
            card = card.field(tr("Notes", "Note"), tr("None yet.", "Ancora nessuna."));
        }
        for (author, body, created) in rows.iter().take(5) {
            card = card.field(
                format!("{} · {}", author, session::age(*created)),
                session::display(body),
            );
        }
        let mut reply = ui::private(card).with_button(ui::button(
            &format!("desk:room:noteadd:{}:{}", room.id, room.revision),
            tr("Add note", "Aggiungi nota"),
        ));
        if rows.len() == 6 {
            reply = reply.with_button(ui::button(
                &format!(
                    "desk:room:notespage:{}:{}:{}",
                    room.id,
                    room.revision,
                    page + 1
                ),
                tr("Older notes", "Note precedenti"),
            ));
        }
        reply = reply.with_button(ui::button(
            &format!("desk:room:manage:{}:{}", room.id, room.revision),
            tr("Manage", "Gestisci"),
        ));
        Ok(reply)
    }

    /// Published FAQ articles offered as saved answers for this room.
    async fn room_answers(&self, scope: &Scope, room: &Room) -> sqlx::Result<Reply> {
        let rows = self.all_articles(scope).await?;
        let choices = rows
            .iter()
            .filter(|row| row.published())
            .map(|row| {
                torero::components::MenuChoice::new(&row.id, session::display(row.title()))
                    .expect("FAQ question")
            })
            .collect::<Vec<_>>();
        if choices.is_empty() {
            return Ok(ui::note(
                tr("No saved answers", "Nessuna risposta salvata"),
                tr(
                    "Publish FAQ articles first, then pick them here.",
                    "Pubblica prima articoli nelle FAQ, poi sceglili qui.",
                ),
            ));
        }
        let menu = torero::components::Menu::new(
            ui::component(&format!(
                "desk:room:answerpick:{}:{}",
                room.id, room.revision
            )),
            Some(tr("Choose a saved answer", "Scegli una risposta salvata").to_owned()),
            choices,
        )
        .map_err(|_| sqlx::Error::Protocol("invalid answers menu".into()))?;
        Ok(ui::note(
            tr("Saved answers", "Risposte salvate"),
            tr(
                "The answer is previewed before posting. Internal notes are never included.",
                "La risposta viene mostrata in anteprima prima della pubblicazione. Le note interne non sono mai incluse.",
            ),
        )
        .with_menu(menu))
    }

    /// Preview one saved answer before posting it in the room.
    pub async fn room_answer_pick(
        &self,
        ctx: &Context,
        scope: &Scope,
        id: &str,
        revision: &str,
    ) -> sqlx::Result<Reply> {
        let [value] = ctx.values() else {
            return Ok(session::stale());
        };
        let Some((room, staff)) = self.bound_room(scope, id, revision).await? else {
            return Ok(session::denied());
        };
        if !staff
            || room.requester == scope.person.as_str()
            || !room.open()
            || room.pending.is_some()
        {
            return Ok(session::denied());
        }
        let Some(article) = self.find_article(scope, value).await? else {
            return Ok(session::stale());
        };
        if !self
            .pending
            .offer(
                scope,
                ctx,
                Prompt::RoomAnswer(
                    room.id.clone(),
                    room.revision,
                    article.id.clone(),
                    article.revision,
                ),
            )
            .await
        {
            return Ok(session::stale());
        }
        let nonce = ctx.interaction_id();
        Ok(ui::private(
            Card::new()
                .title(tr("Post this answer?", "Pubblicare questa risposta?"))
                .text(session::display(article.body())),
        )
        .with_button(ui::button(
            &format!("desk:confirm:{nonce}"),
            tr("Post in channel", "Pubblica nel canale"),
        ))
        .with_button(ui::button(
            &format!("desk:cancel:{nonce}"),
            tr("Cancel", "Annulla"),
        )))
    }

    /// Post a confirmed saved answer in the room channel. Rechecks revision
    /// and assignment; a failed send is reported, never replayed silently.
    pub async fn room_answer_post(
        &self,
        scope: &Scope,
        id: &str,
        revision: i64,
        article: &str,
        article_revision: i64,
    ) -> sqlx::Result<Reply> {
        let Some((room, staff)) = self.bound_room(scope, id, &revision.to_string()).await? else {
            return Ok(session::denied());
        };
        if !staff
            || room.requester == scope.person.as_str()
            || !room.open()
            || room.pending.is_some()
        {
            return Ok(session::denied());
        }
        if room.assigned.as_deref() != Some(scope.person.as_str()) && !scope.admin {
            return Ok(session::denied());
        }
        let Some(found) = self.find_article(scope, article).await? else {
            return Ok(session::stale());
        };
        if found.revision != article_revision {
            return Ok(session::stale());
        }
        let Some(channel) = room
            .channel
            .as_deref()
            .and_then(|raw| MatadorId::parse(raw).ok())
        else {
            return Ok(session::stale());
        };
        let sent = self
            .client
            .channel(&channel)
            .send(&torero::messages::MessagePayload::new(session::display(
                found.body(),
            )))
            .await;
        if sent.is_err() {
            return Ok(ui::note(
                tr("Answer not posted", "Risposta non pubblicata"),
                tr(
                    "The send was not confirmed. Check the channel before trying again.",
                    "L'invio non è stato confermato. Controlla il canale prima di riprovare.",
                ),
            ));
        }
        Ok(ui::note(
            tr("Answer posted", "Risposta pubblicata"),
            tr(
                "The saved answer is now visible in the ticket channel.",
                "La risposta salvata è ora visibile nel canale ticket.",
            ),
        ))
    }

    /// Extended private management view. Permission-changing actions are
    /// shown only to the assigned staff member or an administrator, and the
    /// destructive deletion only to administrators.
    pub fn room_manage_view(&self, scope: &Scope, room: &Room) -> Reply {
        let permits = scope.admin || room.assigned.as_deref() == Some(scope.person.as_str());
        let card = ui::illustrated(
            Card::new()
                .title(format!("#{} {}", room.number, session::display(&room.subject)))
                .text(tr(
                    "Staff actions for this ticket channel. Notes stay private to staff.",
                    "Azioni dello staff per questo canale ticket. Le note restano private allo staff.",
                )),
            self.settings.ticket_desk_scene(),
        )
        .expect("validated ticket artwork");
        let mut reply = ui::private(card);
        if room.open() && room.pending.is_none() {
            if room.assigned.is_none() {
                reply = reply.with_button(ui::button(
                    &format!("desk:room:claim:{}:{}", room.id, room.revision),
                    tr("Claim", "Prendi in carico"),
                ));
            } else if permits {
                reply = reply.with_button(ui::button(
                    &format!("desk:room:release:{}:{}", room.id, room.revision),
                    tr("Return to queue", "Rimetti in coda"),
                ));
            }
            let mut tools: Vec<(&str, &str)> = vec![
                ("priority", tr("Priority", "Priorità")),
                ("notes", tr("Notes", "Note")),
            ];
            if permits {
                tools.extend([
                    ("transfer", tr("Transfer", "Trasferisci")),
                    ("rename", tr("Rename", "Rinomina")),
                    ("addguest", tr("Invite", "Invita")),
                    ("removeguest", tr("Remove guest", "Rimuovi ospite")),
                ]);
            }
            if permits {
                tools.push(("answer", tr("Saved answer", "Risposta salvata")));
            }
            for (op, label) in tools {
                let label = if op == "priority" {
                    format!("{label}: {}", priority_label(room.priority))
                } else {
                    label.to_owned()
                };
                reply = reply.with_button(ui::button(
                    &format!("desk:room:{op}:{}:{}", room.id, room.revision),
                    &label,
                ));
            }
        } else if matches!(room.state.as_str(), "closed" | "archived") {
            reply = reply.with_button(ui::button(
                &format!("desk:room:notes:{}:{}", room.id, room.revision),
                tr("Notes", "Note"),
            ));
            if room.state == "closed" && room.pending.is_none() {
                if room.delete_after.is_some()
                    && let Some(retention) = &room.config.retention
                {
                    let delay = super::retention_label(retention.hours);
                    reply = reply.with_card(
                        Card::new()
                            .title(tr("Automatic removal", "Rimozione automatica"))
                            .text(format!(
                                "{} · {}",
                                delay,
                                tr(
                                    "Text only; attachments are lost.",
                                    "Solo testo; gli allegati vanno persi.",
                                ),
                            )),
                    );
                }
                if room
                    .delete_after
                    .is_none_or(|at| at > crate::app::session::now())
                {
                    reply = reply.with_button(ui::button(
                        &format!("desk:room:reopen:{}:{}", room.id, room.revision),
                        tr("Reopen", "Riapri"),
                    ));
                }
            }
            if room.pending.is_none()
                && room.delete_after.is_none()
                && room.delete_rate_limits >= super::store::MAX_DELETE_RATE_LIMITS
            {
                reply = reply.with_card(
                    Card::new()
                        .title(tr(
                            "Automatic removal paused",
                            "Rimozione automatica sospesa",
                        ))
                        .text(tr(
                            "Matador rate-limited automatic deletion three times. Use Delete channel below to remove it manually, or reopen and close the ticket to reschedule.",
                            "Matador ha limitato tre volte la rimozione automatica. Usa Elimina canale qui sotto per rimuoverlo manualmente, oppure riapri e richiudi il ticket per ripianificarla.",
                        )),
                );
            }
        }
        if room.state == "archived" {
            if let Some(status) = export_status(room) {
                reply = reply.with_card(Card::new().title(tr("Archive", "Archivio")).text(status));
            }
            if room.config.transcript && room.pending.is_none() && room.exported.is_none() {
                reply = reply.with_button(ui::button(
                    &format!("desk:room:export:{}:{}", room.id, room.revision),
                    tr("Export text", "Esporta testo"),
                ));
            }
            let distinct_entry = room.archive_channel.as_deref().is_some_and(|entry| {
                entry.chars().all(|c| c.is_ascii_digit())
                    && Some(entry) != room.channel.as_deref()
                    && room.export_destination.as_deref() == Some(entry)
            });
            if room.exported.is_some() && scope.admin && room.pending.is_none() && distinct_entry {
                reply = reply.with_button(ui::button(
                    &format!("desk:room:delete:{}:{}", room.id, room.revision),
                    tr("Delete channel", "Elimina canale"),
                ));
            }
        }
        reply
    }

    /// Access rules for one guest as the lifecycle state changes, applied by
    /// the transition write so no close or archive claims success before every
    /// participant overwrite is confirmed.
    pub async fn transition_guests(
        &self,
        scope: &Scope,
        room: &Room,
        channel: &MatadorId,
        target: &str,
    ) -> sqlx::Result<bool> {
        let rooms = Rooms(self.tickets.0.clone());
        for guest in rooms.guests(scope, room).await? {
            let Some(rule) = guest_rule(&guest, target) else {
                return Ok(false);
            };
            if self
                .client
                .channel(channel)
                .set_overwrite(&rule)
                .await
                .is_err()
            {
                return Ok(false);
            }
        }
        Ok(true)
    }
}
