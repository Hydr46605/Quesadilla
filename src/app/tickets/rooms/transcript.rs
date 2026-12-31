use std::sync::Arc;
use std::time::Duration;

use sqlx::AnyPool;
use tokio::sync::oneshot;
use torero::commands::PermissionMask;
use torero::components::Card;
use torero::ids::MatadorId;
use torero::messages::{Attachment, MessagePage, MessagePayload};
use torero::resources::{Overwrite, Target};
use torero::{Context, Reply};

use super::super::{Desk, Prompt};
use super::delivery;
use super::store::{Room, Rooms};
use crate::app::language::{Language, tr};
use crate::app::session::{self, Scope};
use crate::app::ui;
use crate::config::ServerSettings;

/// Hard bounds. An export is never truncated: exceeding any bound refuses it.
const MAX_PAGES: usize = 20;
const MAX_MESSAGES: usize = 1000;
const MAX_BYTES: usize = 1 << 20;
/// External writes inside the owned task are given a bounded total budget.
const EXPORT_TIMEOUT: Duration = Duration::from_secs(60);

pub enum Transcript {
    Text(String),
    Deferred,
    /// History changed shape, is unreadable or violates the strict ordering
    /// checks. Never exported, never deleted.
    Refused,
}

fn escape(content: &str) -> String {
    // A JSON string literal escapes CR/LF, quotes and control characters, so
    // a crafted message cannot spoof transcript lines.
    serde_json::to_string(content).unwrap_or_else(|_| "\"\"".into())
}

/// Strict history read shared by the interactive recheck and the owned
/// export task. Returns the ascending (id, author, content) lines only when
/// the history is complete and well-formed.
async fn read_history(
    client: &torero::Client,
    bot: &MatadorId,
    panel: u64,
    channel: &MatadorId,
) -> Result<Vec<(u64, String, String)>, HistoryError> {
    let mut seen = std::collections::BTreeMap::<u64, (String, String)>::new();
    let mut complete = false;
    let mut saw_panel = false;
    let mut bytes = 0usize;
    let mut cursor: Option<u64> = None;
    for _ in 0..MAX_PAGES {
        let page = match cursor {
            None => MessagePage::Latest,
            Some(before) => MessagePage::Before(
                MatadorId::parse(&before.to_string()).map_err(|_| HistoryError::Refused)?,
            ),
        };
        let batch = client.messages(channel, page).await.map_err(|error| {
            if retryable_read(&error) {
                HistoryError::Deferred
            } else {
                HistoryError::Refused
            }
        })?;
        if batch.is_empty() {
            complete = true;
            break;
        }
        let mut minimum = u64::MAX;
        for message in &batch {
            if &message.channel_id != channel {
                return Err(HistoryError::Refused);
            }
            let id = message
                .id
                .as_str()
                .parse::<u64>()
                .map_err(|_| HistoryError::Refused)?;
            if cursor.is_some_and(|last| id >= last) {
                return Err(HistoryError::Refused);
            }
            minimum = minimum.min(id);
            if id == panel {
                // The panel is represented in the database, never copied.
                let author_bot = message.author.as_ref().is_some_and(|a| a.id == *bot);
                let empty = message.content.as_deref().unwrap_or("").is_empty();
                if !author_bot || !empty || saw_panel {
                    return Err(HistoryError::Refused);
                }
                saw_panel = true;
                continue;
            }
            let author = message
                .author
                .as_ref()
                .ok_or(HistoryError::Refused)?
                .id
                .as_str()
                .to_owned();
            let content = message.content.as_deref().ok_or(HistoryError::Refused)?;
            if content.trim().is_empty() || content.contains('\0') {
                return Err(HistoryError::Refused);
            }
            bytes = bytes
                .checked_add(content.len())
                .ok_or(HistoryError::Refused)?;
            if bytes > MAX_BYTES {
                return Err(HistoryError::Refused);
            }
            if seen.insert(id, (author, content.to_owned())).is_some() {
                return Err(HistoryError::Refused);
            }
            if seen.len() > MAX_MESSAGES {
                return Err(HistoryError::Refused);
            }
        }
        cursor = Some(minimum);
    }
    if !complete || !saw_panel {
        return Err(HistoryError::Refused);
    }
    Ok(seen.into_iter().map(|(id, (a, c))| (id, a, c)).collect())
}

enum HistoryError {
    Deferred,
    Refused,
}

fn retryable_read(error: &torero::Error) -> bool {
    matches!(
        error,
        torero::Error::HttpTransport(_)
            | torero::Error::MatadorApi {
                status: 429 | 500..=599,
                ..
            }
    )
}

/// Render the bounded plain-text transcript. Exceeding the byte budget
/// refuses the whole export instead of truncating.
pub(super) fn render_transcript(room: &Room, lines: &[(u64, String, String)]) -> Option<String> {
    let mut text = format!(
        "#{} {}\n{}: {}\n{}: {}\n\n{}:\n{}\n",
        room.number,
        escape(&session::display(&room.subject)),
        tr("Topic", "Motivo"),
        escape(&session::display(&room.topic)),
        tr("Requester", "Richiedente"),
        room.requester,
        tr("Request", "Richiesta"),
        escape(&session::display(&room.body)),
    );
    if let Some(reason) = &room.reason {
        text.push_str(&format!(
            "\n{}: {}\n",
            tr("Close reason", "Motivo di chiusura"),
            escape(&session::display(reason))
        ));
    }
    text.push_str(&format!(
        "\n{}\n\n",
        tr(
            "Conversation follows. Attachments are not copied.",
            "Segue la conversazione. Gli allegati non vengono copiati.",
        )
    ));
    if text.len() > MAX_BYTES {
        return None;
    }
    for (id, author, content) in lines {
        let line = format!("[{id}] {author}: {}\n", escape(content));
        if text.len() + line.len() > MAX_BYTES {
            return None;
        }
        text.push_str(&line);
    }
    Some(text)
}

impl Desk {
    /// Interactive transcript read used by the deletion recheck.
    pub async fn transcript(&self, room: &Room, channel: &MatadorId) -> Transcript {
        let result = async {
            let panel = room
                .panel
                .as_deref()
                .and_then(|id| id.parse::<u64>().ok())
                .ok_or(HistoryError::Refused)?;
            let bot = self
                .settings
                .admins
                .directory
                .bot_id()
                .ok_or(HistoryError::Deferred)?;
            let lines = read_history(&self.client, &bot, panel, channel).await?;
            render_transcript(room, &lines).ok_or(HistoryError::Refused)
        }
        .await;
        match result {
            Ok(text) => Transcript::Text(text),
            Err(HistoryError::Deferred) => Transcript::Deferred,
            Err(HistoryError::Refused) => Transcript::Refused,
        }
    }
}

/// Exact destination evidence required before any byte leaves the bot:
/// the channel must be a text channel under the expected parent with exactly
/// the private staff-archive overwrites, the frozen staff role must still
/// exist and - for source-mode exports - the requester and every guest must
/// still be denied. Free-standing so the click path and the worker share it.
pub(super) async fn destination_verified(
    settings: &ServerSettings,
    pool: &AnyPool,
    scope: &Scope,
    room: &Room,
    destination: &MatadorId,
    entry: bool,
) -> bool {
    let Some(bot) = settings.admins.directory.bot_id() else {
        return false;
    };
    let Some(server) = settings.admins.directory.server(&scope.server) else {
        return false;
    };
    let Ok(staff_role) = MatadorId::parse(&room.staff_role) else {
        return false;
    };
    // A deleted staff role invalidates the whole expectation.
    if server.role_name(&staff_role).is_none() {
        return false;
    }
    let Some(description) = server.channel_description(destination) else {
        return false;
    };
    if description.kind != "text" {
        return false;
    }
    let expected_parent = if entry {
        room.config.archive_category.as_ref()
    } else {
        Some(&room.config.category)
    };
    if description.parent_id.as_ref() != expected_parent {
        return false;
    }
    let mut people = vec![room.requester.clone()];
    if !entry {
        let Ok(guests) = Rooms(pool.clone()).guests(scope, room).await else {
            return false;
        };
        people.extend(guests);
    }
    let build = || -> Option<Vec<Overwrite>> {
        let everyone = Overwrite::new(
            Target::Role(MatadorId::parse(scope.server.as_str()).ok()?),
            PermissionMask::zero(),
            PermissionMask::VIEW_CHANNELS,
        )
        .ok()?;
        let staff = Overwrite::new(
            Target::Role(staff_role.clone()),
            delivery::access(),
            PermissionMask::zero(),
        )
        .ok()?;
        let bot_rule = Overwrite::new(
            Target::Member(bot.clone()),
            delivery::access(),
            PermissionMask::zero(),
        )
        .ok()?;
        let mut rules = vec![everyone, staff, bot_rule];
        if !entry {
            for person in people {
                rules.push(delivery::member_rule(&person, &room.state)?);
            }
        }
        Some(rules)
    };
    let Some(expected) = build() else {
        return false;
    };
    server.matches_channel_overwrites(destination, &expected)
}

impl Desk {
    /// Export the transcript through a bounded owned task. The reservation
    /// with the exact pinned destination is taken before any byte is
    /// uploaded; ambiguity never clears the lock and never retries blindly.
    pub async fn room_export(
        &self,
        scope: &Scope,
        id: &str,
        revision: &str,
    ) -> sqlx::Result<torero::Reply> {
        let rooms = Rooms(self.tickets.0.clone());
        let Some((room, staff)) = self.bound_room(scope, id, revision).await? else {
            return Ok(session::denied());
        };
        if !staff
            || room.requester == scope.person.as_str()
            || room.state != "archived"
            || !room.config.transcript
        {
            return Ok(session::denied());
        }
        if let Some(receipt) = &room.exported {
            return Ok(ui::note(
                tr("Transcript already exported", "Trascrizione già esportata"),
                &format!(
                    "{} · `{}`",
                    tr("Recorded receipt", "Ricevuta registrata"),
                    receipt
                ),
            ));
        }
        if room.pending.as_deref() == Some("export") {
            return Ok(ui::note(
                tr("Export needs verification", "Esportazione da verificare"),
                tr(
                    "An export was interrupted or is still running. Check the archive destination manually before any further action; there is no automatic retry.",
                    "Un'esportazione è stata interrotta o è ancora in corso. Verifica manualmente la destinazione prima di qualsiasi altra azione; non è previsto un nuovo tentativo automatico.",
                ),
            ));
        }
        if room.pending.is_some() {
            return Ok(session::stale());
        }
        // With a configured archive category the only valid destination is the
        // verified entry; without one the archived channel itself is used.
        let entry = room.config.archive_category.is_some();
        let destination = if entry {
            room.archive_channel
                .as_deref()
                .filter(|raw| raw.chars().all(|c| c.is_ascii_digit()))
                .and_then(|raw| MatadorId::parse(raw).ok())
        } else {
            room.channel
                .as_deref()
                .and_then(|raw| MatadorId::parse(raw).ok())
        };
        let Some(destination) = destination else {
            return Ok(ui::note(
                tr("Export unavailable", "Esportazione non disponibile"),
                tr(
                    "The archive entry is missing or unverified, so nothing was exported. Check the archive setup manually.",
                    "La copia archivio manca o non è verificata, quindi non è stato esportato nulla. Verifica manualmente la configurazione.",
                ),
            ));
        };
        if !destination_verified(
            &self.settings,
            &self.tickets.0,
            scope,
            &room,
            &destination,
            entry,
        )
        .await
        {
            return Ok(ui::note(
                tr("Export refused", "Esportazione rifiutata"),
                tr(
                    "The destination access rules do not match the expected private staff archive exactly, so nothing was sent.",
                    "Le regole di accesso della destinazione non corrispondono esattamente all'archivio privato dello staff previsto, quindi non è stato inviato nulla.",
                ),
            ));
        }
        let Ok(permit) = Arc::clone(&self.export_permits).try_acquire_owned() else {
            return Ok(ui::note(
                tr("Exports busy", "Esportazioni occupate"),
                tr(
                    "Other exports are running. Try again in a moment.",
                    "Altre esportazioni sono in corso. Riprova tra poco.",
                ),
            ));
        };
        let Some(reserved) = rooms
            .export_reserve(scope, &room, destination.as_str())
            .await?
        else {
            return Ok(session::stale());
        };
        let pool = self.tickets.0.clone();
        let client = self.client.clone();
        let settings = self.settings.clone();
        let scope_task = scope.clone();
        let room_task = room.clone();
        let (done, wait) = oneshot::channel::<bool>();
        let lang = Language::current();
        tokio::spawn(async move {
            let _permit = permit;
            lang.scope(async move {
                let outcome = tokio::time::timeout(EXPORT_TIMEOUT, async move {
                    export_run(ExportJob {
                        pool,
                        client,
                        settings,
                        scope: scope_task,
                        room: room_task,
                        destination,
                        entry,
                        reserved,
                    })
                    .await
                })
                .await;
                // Timeout or panic both leave pending='export' for manual
                // verification: the write outcome is unknown.
                let _ = done.send(matches!(outcome, Ok(ExportOutcome::Exported)));
            })
            .await;
        });
        match tokio::time::timeout(Duration::from_secs(1), wait).await {
            Ok(Ok(true)) => Ok(ui::note(
                tr("Transcript exported", "Trascrizione esportata"),
                tr(
                    "The transcript was delivered to the staff archive.",
                    "La trascrizione è stata consegnata nell'archivio dello staff.",
                ),
            )),
            Ok(Ok(false)) => Ok(ui::note(
                tr("Export not completed", "Esportazione non completata"),
                tr(
                    "Nothing was recorded. If the lock is clear you may try again; otherwise verify the destination manually.",
                    "Nulla è stato registrato. Se il blocco è stato rilasciato puoi riprovare; altrimenti verifica manualmente la destinazione.",
                ),
            )),
            _ => Ok(ui::note(
                tr("Export in progress", "Esportazione in corso"),
                tr(
                    "The export is running in the background. Check /ticket or Manage in a few moments.",
                    "L'esportazione è in corso in background. Controlla /ticket o Gestisci tra qualche istante.",
                ),
            )),
        }
    }
}

/// Edit the persistent panel in place from the freshest row. Never re-sends.
async fn refresh_panel_now(
    client: &torero::Client,
    settings: &crate::config::ServerSettings,
    rooms: &Rooms,
    scope: &Scope,
    room: &Room,
) {
    if let (Some(source), Some(panel)) = (&room.channel, &room.panel)
        && let (Ok(source), Ok(panel)) = (MatadorId::parse(source), MatadorId::parse(panel))
        && let Ok(Some(current)) = rooms.find(scope, &room.id).await
    {
        let _ = client
            .channel(&source)
            .edit_message(&panel, &super::panel::panel(settings, &current))
            .await;
    }
}

/// The owned export task: strict read, exactly one upload and one send, then
/// the unique recording compare-and-swap. Returns true only when the export
/// is durably recorded. A pre-write failure releases the lock; any ambiguous
/// outcome keeps pending='export' for manual verification.
pub(super) struct ExportJob {
    pub(super) pool: AnyPool,
    pub(super) client: torero::Client,
    pub(super) settings: Arc<ServerSettings>,
    pub(super) scope: Scope,
    pub(super) room: Room,
    pub(super) destination: MatadorId,
    pub(super) entry: bool,
    pub(super) reserved: i64,
}

pub(super) enum ExportOutcome {
    Exported,
    Deferred,
    Refused,
    Unconfirmed,
}

pub(super) async fn export_run(job: ExportJob) -> ExportOutcome {
    let rooms = Rooms(job.pool.clone());
    let Some(channel) = job
        .room
        .channel
        .as_deref()
        .and_then(|raw| MatadorId::parse(raw).ok())
    else {
        let _ = rooms
            .export_clear(&job.scope, &job.room, job.reserved)
            .await;
        return ExportOutcome::Refused;
    };
    match job.read(&channel).await {
        Ok(text) if job.destination_verified().await => job.deliver(&rooms, text).await,
        Ok(_) | Err(HistoryError::Deferred) => job.clear(&rooms, ExportOutcome::Deferred).await,
        Err(HistoryError::Refused) => job.clear(&rooms, ExportOutcome::Refused).await,
    }
}

impl ExportJob {
    async fn read(&self, channel: &MatadorId) -> Result<String, HistoryError> {
        let panel = self
            .room
            .panel
            .as_deref()
            .and_then(|id| id.parse::<u64>().ok())
            .ok_or(HistoryError::Refused)?;
        let bot = self
            .settings
            .admins
            .directory
            .bot_id()
            .ok_or(HistoryError::Deferred)?;
        let lines = read_history(&self.client, &bot, panel, channel).await?;
        render_transcript(&self.room, &lines).ok_or(HistoryError::Refused)
    }

    async fn destination_verified(&self) -> bool {
        destination_verified(
            &self.settings,
            &self.pool,
            &self.scope,
            &self.room,
            &self.destination,
            self.entry,
        )
        .await
    }

    async fn clear(&self, rooms: &Rooms, outcome: ExportOutcome) -> ExportOutcome {
        let _ = rooms
            .export_clear(&self.scope, &self.room, self.reserved)
            .await;
        self.refresh(rooms).await;
        outcome
    }

    async fn deliver(&self, rooms: &Rooms, text: String) -> ExportOutcome {
        let Some(receipt) = self.send(&text).await else {
            return ExportOutcome::Unconfirmed;
        };
        if !self.record(rooms, &receipt, &text).await {
            return ExportOutcome::Unconfirmed;
        }
        self.refresh(rooms).await;
        ExportOutcome::Exported
    }

    async fn record(&self, rooms: &Rooms, receipt: &MatadorId, text: &str) -> bool {
        matches!(
            rooms
                .export_finish(
                    &self.scope,
                    &self.room,
                    self.reserved,
                    receipt.as_str(),
                    text
                )
                .await,
            Ok(true)
        )
    }

    async fn send(&self, text: &str) -> Option<MatadorId> {
        let channel = self.client.channel(&self.destination);
        let file = channel
            .upload(
                &format!("ticket-{:04}.txt", self.room.number),
                text.as_bytes().to_vec(),
            )
            .await
            .ok()?;
        // After upload, drift keeps the reservation for manual verification.
        if !self.destination_verified().await {
            return None;
        }
        channel
            .send(&self.payload(file))
            .await
            .ok()?
            .map(|message| message.id)
    }

    fn payload(&self, file: Attachment) -> MessagePayload {
        MessagePayload::new(format!(
            "#{} {} · {}",
            self.room.number,
            session::display(&self.room.subject),
            tr(
                "Text transcript. Attachments are not included.",
                "Trascrizione testuale. Gli allegati non sono inclusi."
            )
        ))
        .with_file(file)
    }

    async fn refresh(&self, rooms: &Rooms) {
        refresh_panel_now(&self.client, &self.settings, rooms, &self.scope, &self.room).await;
    }
}

impl Desk {
    /// Admin-only deletion step one: explicit warning, bound to the exact
    /// ticket, channel, revision and person through the pending slot. Only
    /// offered after a successful export to a distinct verified archive entry.
    pub async fn room_delete_confirm(
        &self,
        ctx: &Context,
        scope: &Scope,
        room: &Room,
    ) -> sqlx::Result<Reply> {
        if !scope.admin || room.state != "archived" || room.exported.is_none() {
            return Ok(session::denied());
        }
        let Some(entry) = room.archive_channel.as_deref() else {
            return Ok(ui::note(
                tr("Deletion unavailable", "Eliminazione non disponibile"),
                tr(
                    "Deletion requires a verified archive entry in a separate channel. Export first, or remove the channel manually.",
                    "L'eliminazione richiede una copia verificata in un canale archivio separato. Esporta prima, oppure rimuovi il canale manualmente.",
                ),
            ));
        };
        if Some(entry) == room.channel.as_deref() || !entry.chars().all(|c| c.is_ascii_digit()) {
            return Ok(ui::note(
                tr("Deletion unavailable", "Eliminazione non disponibile"),
                tr(
                    "The transcript must live in a distinct archive channel. Clean up the source channel manually instead.",
                    "La trascrizione deve trovarsi in un canale archivio distinto. Pulisci manualmente il canale di origine.",
                ),
            ));
        }
        if !self
            .pending
            .offer(
                scope,
                ctx,
                Prompt::RoomDelete(room.id.clone(), room.revision),
            )
            .await
        {
            return Ok(session::stale());
        }
        let nonce = ctx.interaction_id();
        Ok(ui::private(
            Card::new()
                .title(tr("Delete channel permanently?", "Eliminare definitivamente il canale?"))
                .text(tr(
                    "The text transcript stays in the archive channel. Attachments are not included in the export and are lost. This cannot be undone.",
                    "La trascrizione testuale resta nel canale archivio. Gli allegati non sono inclusi nell'esportazione e vanno persi. L'azione è irreversibile.",
                )),
        )
        .with_button(ui::button(
            &format!("desk:confirm:{nonce}"),
            tr("Delete permanently", "Elimina definitivamente"),
        ))
        .with_button(ui::button(
            &format!("desk:cancel:{nonce}"),
            tr("Cancel", "Annulla"),
        )))
    }

    /// Deletion step two. Every fact is re-verified before the destructive
    /// write: the archive receipt must be fetchable around its exact id in
    /// the persisted destination with the bot as author, and the re-read
    /// history must equal the stored export byte-for-byte. The delete lock is
    /// taken before the SDK delete so a double confirmation cannot race, and
    /// an unconfirmed deletion is never retried.
    pub async fn room_delete(&self, scope: &Scope, id: &str, revision: i64) -> sqlx::Result<Reply> {
        if !scope.admin {
            return Ok(session::denied());
        }
        let Some((room, _)) = self.bound_room(scope, id, &revision.to_string()).await? else {
            return Ok(session::denied());
        };
        let fail_closed = |reply_text: &'static str| {
            ui::note(tr("Deletion refused", "Eliminazione rifiutata"), reply_text)
        };
        if room.state != "archived" || room.pending.is_some() {
            return Ok(session::denied());
        }
        match self
            .delete_verified(scope, &room, DeleteOrigin::Manual)
            .await?
        {
            DeleteOutcome::Deleted => Ok(ui::note(
                tr("Channel deleted", "Canale eliminato"),
                tr(
                    "The transcript remains available in the archive channel.",
                    "La trascrizione resta disponibile nel canale archivio.",
                ),
            )),
            DeleteOutcome::NoExport => Ok(fail_closed(tr(
                "No verified export exists. Remove the channel manually if needed.",
                "Non esiste un'esportazione verificata. Rimuovi manualmente il canale se necessario.",
            ))),
            DeleteOutcome::BadEntry => Ok(fail_closed(tr(
                "The transcript must live in the persisted distinct archive channel. Clean up the source channel manually instead.",
                "La trascrizione deve trovarsi nel canale archivio distinto registrato. Pulisci manualmente il canale di origine.",
            ))),
            DeleteOutcome::ParseFailure => Ok(session::stale()),
            DeleteOutcome::NoBot => Ok(fail_closed(tr(
                "The bot identity is unknown, so the archive receipt cannot be verified. Clean up manually.",
                "L'identità del bot è sconosciuta, quindi la ricevuta archivio non può essere verificata. Pulisci manualmente.",
            ))),
            DeleteOutcome::EvidenceLost
            | DeleteOutcome::ReceiptFailed
            | DeleteOutcome::Deferred => Ok(fail_closed(tr(
                "The archive receipt could not be verified. Nothing was deleted; clean up manually if needed.",
                "La ricevuta archivio non ha potuto essere verificata. Non è stato eliminato nulla; pulisci manualmente se necessario.",
            ))),
            DeleteOutcome::HistoryUnreadable => Ok(fail_closed(tr(
                "The history cannot be verified completely. Remove the channel manually instead.",
                "La cronologia non può essere verificata completamente. Rimuovi manualmente il canale.",
            ))),
            DeleteOutcome::HistoryChanged => Ok(fail_closed(tr(
                "The channel history changed since the export, so nothing was deleted. Review the channel and clean up manually.",
                "La cronologia del canale è cambiata dall'esportazione, quindi non è stato eliminato nulla. Controlla il canale e pulisci manualmente.",
            ))),
            DeleteOutcome::RaceLost => Ok(session::stale()),
            DeleteOutcome::Ambiguous => Ok(fail_closed(tr(
                "The deletion was not confirmed. The channel state is unknown: verify it manually. The transcript is safe in the archive.",
                "L'eliminazione non è stata confermata. Lo stato del canale è sconosciuto: verificalo manualmente. La trascrizione è al sicuro nell'archivio.",
            ))),
            DeleteOutcome::FinishLost => Ok(fail_closed(tr(
                "The channel was deleted but the record update was lost. The archive copy is complete; verify the ticket row manually.",
                "Il canale è stato eliminato ma l'aggiornamento del record è andato perso. La copia archivio è completa; verifica manualmente la riga del ticket.",
            ))),
        }
    }

    /// Shared destructive core of channel deletion, used by the interactive
    /// admin path and the unattended retention sweep. Every fact is
    /// re-verified before the destructive write: the archive receipt must be
    /// fetchable around its exact id in the persisted destination with the
    /// bot as author, and the re-read history must equal the stored export
    /// byte-for-byte. The delete lock is taken before the SDK delete so a
    /// double confirmation cannot race, and an unconfirmed deletion is never
    /// retried. Scheduled deletions additionally re-validate the owner, the
    /// current policy and both channels' access rules immediately before the
    /// reservation, which itself requires the expiry still due, the schedule
    /// still armed and the template unchanged.
    pub(in crate::app) async fn delete_verified(
        &self,
        scope: &Scope,
        room: &Room,
        origin: DeleteOrigin,
    ) -> sqlx::Result<DeleteOutcome> {
        let saved = Rooms(self.tickets.0.clone())
            .transcript_text(scope, room)
            .await?;
        let (Some(saved), Some(entry), Some(receipt), Some(destination)) = (
            saved,
            room.archive_channel.clone(),
            room.exported.clone(),
            room.export_destination.clone(),
        ) else {
            return Ok(DeleteOutcome::NoExport);
        };
        if entry != destination
            || Some(entry.as_str()) == room.channel.as_deref()
            || !entry.chars().all(|c| c.is_ascii_digit())
        {
            return Ok(DeleteOutcome::BadEntry);
        }
        let (Some(channel), Ok(archive), Ok(receipt_id)) = (
            room.channel
                .as_deref()
                .and_then(|raw| MatadorId::parse(raw).ok()),
            MatadorId::parse(&entry),
            MatadorId::parse(&receipt),
        ) else {
            return Ok(DeleteOutcome::ParseFailure);
        };
        let Some(bot) = self.settings.admins.directory.bot_id() else {
            return Ok(DeleteOutcome::NoBot);
        };
        let mut scheduled_revision = None;
        if matches!(origin, DeleteOrigin::Scheduled) {
            // Immediately before the destructive reservation: owner, policy
            // and the exact source rules are re-validated, and the archive
            // entry must still carry its private staff-archive overwrites.
            // Drift anywhere stops the deletion.
            let evidence =
                super::retention::evidence_kind(&self.settings, &self.tickets.0, scope, room).await;
            let revision = match evidence {
                super::retention::Evidence::Valid(revision) => revision,
                super::retention::Evidence::Transient => return Ok(DeleteOutcome::Deferred),
                super::retention::Evidence::Mismatch => return Ok(DeleteOutcome::EvidenceLost),
            };
            if !destination_verified(&self.settings, &self.tickets.0, scope, room, &archive, true)
                .await
            {
                return Ok(DeleteOutcome::Deferred);
            }
            scheduled_revision = Some(revision);
        }
        // The recorded transcript receipt must still be fetchable in the
        // persisted destination, written by this bot.
        let around = self
            .client
            .messages(&archive, MessagePage::Around(receipt_id.clone()))
            .await;
        let verified = match around {
            Ok(batch) => batch.iter().any(|message| {
                message.id == receipt_id
                    && message.channel_id == archive
                    && message.author.as_ref().is_some_and(|a| a.id == bot)
            }),
            Err(error) if matches!(origin, DeleteOrigin::Scheduled) && retryable_read(&error) => {
                return Ok(DeleteOutcome::Deferred);
            }
            Err(_) => false,
        };
        if !verified {
            return Ok(DeleteOutcome::ReceiptFailed);
        }
        let current = match self.transcript(room, &channel).await {
            Transcript::Text(current) => current,
            Transcript::Deferred if matches!(origin, DeleteOrigin::Scheduled) => {
                return Ok(DeleteOutcome::Deferred);
            }
            Transcript::Deferred | Transcript::Refused => {
                return Ok(DeleteOutcome::HistoryUnreadable);
            }
        };
        if current != saved {
            return Ok(DeleteOutcome::HistoryChanged);
        }
        if matches!(origin, DeleteOrigin::Scheduled) {
            // History pagination can outlive the first evidence check. Prove
            // owner, policy and both channel rule sets again immediately
            // before taking the destructive reservation.
            let evidence =
                super::retention::evidence_kind(&self.settings, &self.tickets.0, scope, room).await;
            let revision = match evidence {
                super::retention::Evidence::Valid(revision) => revision,
                super::retention::Evidence::Transient => return Ok(DeleteOutcome::Deferred),
                super::retention::Evidence::Mismatch => return Ok(DeleteOutcome::EvidenceLost),
            };
            if !destination_verified(&self.settings, &self.tickets.0, scope, room, &archive, true)
                .await
            {
                return Ok(DeleteOutcome::Deferred);
            }
            scheduled_revision = Some(revision);
        }
        let rooms = Rooms(self.tickets.0.clone());
        let reserved = match &origin {
            DeleteOrigin::Manual => rooms.delete_reserve(scope, room).await?,
            DeleteOrigin::Scheduled => {
                let Some(revision) = scheduled_revision else {
                    return Ok(DeleteOutcome::EvidenceLost);
                };
                rooms
                    .delete_reserve_scheduled(
                        scope.server.as_str(),
                        &room.id,
                        room.revision,
                        revision,
                        session::now(),
                    )
                    .await?
            }
        };
        let Some(reserved) = reserved else {
            return Ok(DeleteOutcome::RaceLost);
        };
        match self.client.channel(&channel).delete().await {
            Ok(()) | Err(torero::Error::MatadorApi { status: 404, .. }) => {}
            Err(torero::Error::MatadorApi { status: 429, .. })
                if matches!(origin, DeleteOrigin::Scheduled) =>
            {
                return if rooms
                    .record_delete_rate_limit(scope, room, reserved)
                    .await?
                {
                    Ok(DeleteOutcome::Deferred)
                } else {
                    Ok(DeleteOutcome::RaceLost)
                };
            }
            Err(_) => return Ok(DeleteOutcome::Ambiguous),
        }
        if !rooms.delete_finish(scope, room, reserved).await? {
            return Ok(DeleteOutcome::FinishLost);
        }
        let actor = match &origin {
            DeleteOrigin::Manual => Some(&scope.person),
            DeleteOrigin::Scheduled => None,
        };
        self.settings.logbook.ticket(
            &scope.server,
            actor,
            room.number,
            crate::app::logbook::TicketEvent::Deleted,
        );
        Ok(DeleteOutcome::Deleted)
    }
}

/// What kind of deletion flow runs the shared destructive core. There is no
/// boolean authority bypass: the scheduled mode must prove the template
/// revision it was approved under inside its reserve compare-and-swap.
pub(in crate::app) enum DeleteOrigin {
    Manual,
    Scheduled,
}

/// Fine-grained result of the shared deletion core. The interactive path
/// maps each to its exact staff-facing message; the sweep disarms on any
/// evidence failure and never retries an ambiguous outcome.
pub(in crate::app) enum DeleteOutcome {
    Deleted,
    NoExport,
    BadEntry,
    ParseFailure,
    NoBot,
    EvidenceLost,
    ReceiptFailed,
    HistoryUnreadable,
    HistoryChanged,
    Deferred,
    RaceLost,
    Ambiguous,
    FinishLost,
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::matchers::{method, path, query_param, query_param_is_missing};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn client(api: &MockServer) -> torero::Client {
        torero::Client::with_origin(
            api.uri().parse().unwrap(),
            torero::BotToken::parse("fixture").unwrap(),
        )
        .unwrap()
    }

    fn channel() -> MatadorId {
        MatadorId::parse("900").unwrap()
    }

    fn bot() -> MatadorId {
        MatadorId::parse("77").unwrap()
    }

    async fn mount_history(api: &MockServer, latest: serde_json::Value) {
        Mock::given(method("GET"))
            .and(path("/api/v1/channels/900/messages"))
            .and(query_param_is_missing("before"))
            .respond_with(ResponseTemplate::new(200).set_body_json(latest))
            .mount(api)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/v1/channels/900/messages"))
            .and(query_param("before", "901"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([])))
            .mount(api)
            .await;
    }

    fn good_batch() -> serde_json::Value {
        serde_json::json!([
            {"id":"950","channel_id":"900","content":"hi","author":{"id":"42"}},
            {"id":"949","channel_id":"900","content":"yo","author":{"id":"25"}},
            {"id":"901","channel_id":"900","author":{"id":"77"}}
        ])
    }

    async fn read(api: &MockServer) -> Option<Vec<(u64, String, String)>> {
        read_history(&client(api), &bot(), 901, &channel())
            .await
            .ok()
    }

    #[tokio::test]
    async fn strict_history_reads_chronological_and_skips_panel() {
        let api = MockServer::start().await;
        mount_history(&api, good_batch()).await;
        let lines = read(&api).await.expect("well-formed history must read");
        assert_eq!(
            lines,
            vec![
                (949, "25".into(), "yo".into()),
                (950, "42".into(), "hi".into()),
            ],
            "ascending by id, panel skipped"
        );
    }

    #[tokio::test]
    async fn strict_history_refuses_missing_or_blank_content() {
        for message in [
            serde_json::json!({"id":"950","channel_id":"900","author":{"id":"42"}}),
            serde_json::json!({"id":"950","channel_id":"900","content":"  ","author":{"id":"42"}}),
            serde_json::json!({"id":"950","channel_id":"900","content":"a\0b","author":{"id":"42"}}),
        ] {
            let api = MockServer::start().await;
            let mut batch = good_batch();
            batch.as_array_mut().unwrap().insert(0, message);
            mount_history(&api, batch).await;
            assert!(read(&api).await.is_none(), "must be refused");
        }
    }

    #[tokio::test]
    async fn strict_history_refuses_missing_author_wrong_channel_and_bad_panel() {
        for message in [
            serde_json::json!({"id":"950","channel_id":"900","content":"hi"}),
            serde_json::json!({"id":"950","channel_id":"999","content":"hi","author":{"id":"42"}}),
        ] {
            let api = MockServer::start().await;
            let mut batch = good_batch();
            batch.as_array_mut().unwrap().insert(0, message);
            mount_history(&api, batch).await;
            assert!(read(&api).await.is_none(), "must be refused");
        }
        for panel in [
            serde_json::json!({"id":"901","channel_id":"900","content":"forged","author":{"id":"77"}}),
            serde_json::json!({"id":"901","channel_id":"900","author":{"id":"42"}}),
        ] {
            let api = MockServer::start().await;
            let batch = serde_json::json!([
                {"id":"950","channel_id":"900","content":"hi","author":{"id":"42"}},
                panel
            ]);
            mount_history(&api, batch).await;
            assert!(read(&api).await.is_none(), "{panel} must be refused");
        }
    }

    #[tokio::test]
    async fn strict_history_refuses_absent_panel_and_repeats() {
        let api = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/v1/channels/900/messages"))
            .and(query_param_is_missing("before"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([
                {"id":"950","channel_id":"900","content":"hi","author":{"id":"42"}}
            ])))
            .mount(&api)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/v1/channels/900/messages"))
            .and(query_param("before", "950"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([])))
            .mount(&api)
            .await;
        assert!(read(&api).await.is_none(), "a missing panel refuses");

        let api = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/v1/channels/900/messages"))
            .and(query_param_is_missing("before"))
            .respond_with(ResponseTemplate::new(200).set_body_json(good_batch()))
            .mount(&api)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/v1/channels/900/messages"))
            .and(query_param("before", "901"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([
                {"id":"950","channel_id":"900","content":"hi","author":{"id":"42"}}
            ])))
            .mount(&api)
            .await;
        assert!(read(&api).await.is_none(), "a repeated id refuses");
    }

    #[tokio::test]
    async fn strict_history_refuses_neverending_pages() {
        struct Endless;
        impl wiremock::Respond for Endless {
            fn respond(&self, request: &wiremock::Request) -> ResponseTemplate {
                let before = request
                    .url
                    .query_pairs()
                    .find(|(key, _)| key == "before")
                    .map(|(_, value)| value.parse::<u64>().unwrap_or(960))
                    .unwrap_or(960);
                let batch = serde_json::json!([
                    {"id":(before-1).to_string(),"channel_id":"900","content":"x","author":{"id":"42"}},
                    {"id":(before-2).to_string(),"channel_id":"900","content":"y","author":{"id":"25"}}
                ]);
                ResponseTemplate::new(200).set_body_json(batch)
            }
        }
        let api = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/v1/channels/900/messages"))
            .respond_with(Endless)
            .mount(&api)
            .await;
        assert!(
            read(&api).await.is_none(),
            "twenty nonempty pages without an end refuse"
        );
    }

    #[test]
    fn render_escapes_lines_and_refuses_overflow() {
        let room = crate::app::tickets::rooms::Room {
            id: "9".into(),
            requester: "42".into(),
            number: 1,
            subject: "s".into(),
            body: "line one\nline two".into(),
            topic: "t".into(),
            config: crate::app::tickets::rooms::RoomConfig {
                category: MatadorId::parse("50").unwrap(),
                staff: MatadorId::parse("60").unwrap(),
                prefix: "ticket".into(),
                archive_category: None,
                transcript: true,
                retention: None,
            },
            template_revision: 1,
            staff_role: "60".into(),
            channel: Some("900".into()),
            panel: Some("901".into()),
            assigned: None,
            state: "archived".into(),
            pending: None,
            reason: Some("done".into()),
            revision: 5,
            updated: 1,
            priority: 0,
            archive_channel: None,
            exported: None,
            export_destination: None,
            delete_after: None,
            cleanup_next: None,
            delete_rate_limits: 0,
        };
        let lines = vec![(949, "25".into(), "a\nb\r\n\"q\"".to_owned())];
        let text = render_transcript(&room, &lines).unwrap();
        assert!(
            text.contains("[949] 25: \"a\\nb\\r\\n\\\"q\\\"\""),
            "content is a single escaped line: {text}"
        );
        let huge = vec![(949, "25".into(), "x".repeat(1_100_000))];
        assert!(
            render_transcript(&room, &huge).is_none(),
            "over the byte budget refuses instead of truncating"
        );
    }

    #[test]
    fn export_status_prefers_pending_delete_warning_over_receipt() {
        let room = crate::app::tickets::rooms::Room {
            id: "9".into(),
            requester: "42".into(),
            number: 1,
            subject: "s".into(),
            body: "b".into(),
            topic: "t".into(),
            config: crate::app::tickets::rooms::RoomConfig {
                category: MatadorId::parse("50").unwrap(),
                staff: MatadorId::parse("60").unwrap(),
                prefix: "ticket".into(),
                archive_category: None,
                transcript: true,
                retention: None,
            },
            template_revision: 1,
            staff_role: "60".into(),
            channel: Some("900".into()),
            panel: Some("901".into()),
            assigned: None,
            state: "archived".into(),
            pending: Some("delete".into()),
            reason: None,
            revision: 5,
            updated: 1,
            priority: 0,
            archive_channel: Some("950".into()),
            exported: Some("911".into()),
            export_destination: Some("950".into()),
            delete_after: None,
            cleanup_next: None,
            delete_rate_limits: 0,
        };
        let status = crate::app::tickets::rooms::tools::export_status(&room).unwrap();
        assert!(
            status.contains("Deletion outcome unknown"),
            "pending delete surfaces the manual verification warning: {status}"
        );
        assert!(
            !status.contains("`911`"),
            "the receipt alone must not hide the warning: {status}"
        );
        let settled = crate::app::tickets::rooms::Room {
            pending: None,
            ..room
        };
        let status = crate::app::tickets::rooms::tools::export_status(&settled).unwrap();
        assert!(
            status.contains("`911`"),
            "without a pending lock the receipt is shown: {status}"
        );
    }
}
