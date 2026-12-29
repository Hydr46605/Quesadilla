use std::collections::{HashMap, HashSet};
use std::time::Duration;

use tokio::sync::Mutex;
use tokio::time::{Instant, timeout_at};
use torero::commands::PermissionMask;
use torero::components::Card;
use torero::ids::{MatadorId, ServerId};
use torero::messages::MessagePage;
use torero::{Client, Context, Reply, Result, ServerCache};

use crate::app::language::tr;
use crate::app::ui;

const MAX_PENDING: usize = 128;
const EXPIRY: Duration = Duration::from_secs(30);
const BUDGET: Duration = Duration::from_millis(2200);

pub(in crate::app) fn permitted(ctx: &Context) -> bool {
    ctx.ids().permissions.is_some_and(|p| {
        p.contains(PermissionMask::ADMINISTRATOR)
            || p.contains(PermissionMask::MANAGE_MESSAGES | PermissionMask::READ_HISTORY)
    })
}

struct Selection {
    person: MatadorId,
    nonce: MatadorId,
    expires: Instant,
    targets: Vec<MatadorId>,
}

pub(super) struct Cleanup {
    directory: ServerCache,
    client: Client,
    pending: Mutex<HashMap<(ServerId, MatadorId), Selection>>,
    writing: Mutex<()>,
}

fn refusal(reason: &str) -> Reply {
    ui::note(
        tr("No messages deleted", "Nessun messaggio eliminato"),
        reason,
    )
}

fn stale() -> Reply {
    refusal(tr(
        "This selection is no longer valid. Run /clear again.",
        "La selezione non è più valida. Ripeti /clear.",
    ))
}

impl Cleanup {
    pub(super) fn new(directory: ServerCache, client: Client) -> Self {
        Self {
            directory,
            client,
            pending: Mutex::default(),
            writing: Mutex::new(()),
        }
    }

    pub(super) async fn handle(&self, ctx: &Context) -> Result<Reply> {
        let ids = ctx.ids();
        let (Some(server), Some(channel), Some(person)) =
            (&ids.server_id, &ids.channel_id, &ids.person_id)
        else {
            return Ok(refusal(tr(
                "Open /clear in a server channel.",
                "Usa /clear in un canale del server.",
            )));
        };
        if !permitted(ctx) {
            return Ok(refusal(if ids.permissions.is_none() {
                tr(
                    "Matador didn't send your permissions for this action.",
                    "Matador non ha comunicato i tuoi permessi per questa azione.",
                )
            } else {
                tr(
                    "You need Manage messages and Read history in this channel.",
                    "In questo canale devi poter gestire i messaggi e leggere la cronologia.",
                )
            }));
        }
        if !self
            .directory
            .server(server)
            .is_some_and(|s| s.text_channels().contains_key(channel))
        {
            return Ok(refusal(tr(
                "I can't verify this server's text channel. Try again after reconnecting.",
                "Non riesco a verificare il canale di testo. Riprova dopo la riconnessione.",
            )));
        }
        let deadline = Instant::now() + BUDGET;
        let key = (server.clone(), channel.clone());
        if ctx.is_command() {
            let Some(n) = ctx
                .number_option("count")
                .or_else(|| ctx.text_option("count")?.parse::<u8>().ok().map(f64::from))
                .filter(|n| (1.0..=10.0).contains(n) && n.fract() == 0.0)
            else {
                return Ok(refusal(tr(
                    "Enter a whole number from 1 to 10.",
                    "Inserisci un numero intero da 1 a 10.",
                )));
            };
            let Ok(Ok((targets, window))) =
                timeout_at(deadline, self.recent(channel, n as usize)).await
            else {
                return Ok(refusal(tr(
                    "I couldn't verify the latest messages and pins. Check my channel access and retry.",
                    "Non ho potuto verificare gli ultimi messaggi e quelli fissati. Controlla il mio accesso al canale e riprova.",
                )));
            };
            if targets.is_empty() {
                return Ok(refusal(tr(
                    "There are no unpinned messages in that selection.",
                    "Tra questi messaggi non ce ne sono da eliminare.",
                )));
            }
            let mut pending = self.pending.lock().await;
            pending.retain(|_, s| s.expires > Instant::now());
            if !pending.contains_key(&key) && pending.len() >= MAX_PENDING {
                return Ok(refusal(tr(
                    "Try again in 30 seconds.",
                    "Riprova tra 30 secondi.",
                )));
            }
            let nonce = ctx.interaction_id();
            let channel_name = self
                .directory
                .server(server)
                .and_then(|s| s.text_channels().get(channel).cloned())
                .map(|name| format!("#{}", name.replace('@', "＠")))
                .unwrap_or_else(|| channel.to_string());
            let card=Card::new()
                .title(format!("{}: {}",tr("Messages to delete","Messaggi da eliminare"),targets.len()))
                .text(tr(
                    "Only the listed messages will be deleted. Confirm within 30 seconds. This cannot be undone.",
                    "Eliminerò solo i messaggi elencati. Conferma entro 30 secondi. Non potrai recuperarli."
                ))
                .field(tr("Channel","Canale"),channel_name)
                .field(tr("Channel ID","ID canale"),channel.as_str())
                .field(tr("Checked","Controllati"),window.to_string())
                .field(tr("Pins skipped","Fissati esclusi"),(window-targets.len()).to_string())
                .field("ID",targets.iter().map(MatadorId::as_str).collect::<Vec<_>>().join("\n"));
            pending.insert(
                key,
                Selection {
                    person: person.clone(),
                    nonce: nonce.clone(),
                    expires: Instant::now() + EXPIRY,
                    targets,
                },
            );
            return Ok(ui::private(card)
                .with_button(ui::button(
                    &format!("cleanup:cancel:{nonce}"),
                    tr("Cancel", "Annulla"),
                ))
                .with_button(ui::button(
                    &format!("cleanup:delete:{nonce}"),
                    tr("Delete permanently", "Elimina definitivamente"),
                )));
        }
        let Some((action, nonce)) = ctx.component_argument().and_then(|s| s.split_once(':')) else {
            return Ok(stale());
        };
        let selection = {
            let mut pending = self.pending.lock().await;
            let Some(row) = pending.get(&key) else {
                return Ok(stale());
            };
            if row.person != *person
                || row.nonce.as_str() != nonce
                || !matches!(action, "cancel" | "delete")
            {
                return Ok(stale());
            }
            pending.remove(&key).expect("checked under lock")
        };
        if action == "cancel" {
            return Ok(refusal(tr("Cleanup cancelled.", "Pulizia annullata.")).update());
        }
        if selection.expires <= Instant::now() {
            return Ok(stale());
        }
        let Ok(_guard) = self.writing.try_lock() else {
            return Ok(refusal(tr(
                "Another cleanup is running. Start again shortly.",
                "È già in corso una pulizia. Riprova tra poco.",
            )));
        };
        let Ok(Ok(pins)) = timeout_at(deadline, self.client.channel(channel).pins()).await else {
            return Ok(refusal(tr(
                "I couldn't recheck pinned messages.",
                "Non riesco a ricontrollare i messaggi fissati.",
            )));
        };
        if pins
            .iter()
            .any(|m| m.id.as_str().starts_with('0') || selection.targets.contains(&m.id))
            || Instant::now() >= selection.expires
        {
            return Ok(stale());
        }
        let mut deleted = 0;
        for message in &selection.targets {
            if Instant::now() >= deadline
                || !matches!(
                    timeout_at(deadline, self.client.delete_message(channel, message)).await,
                    Ok(Ok(()))
                )
            {
                break;
            }
            deleted += 1;
        }
        let detail = if deleted == selection.targets.len() {
            tr(
                "Matador confirmed every deletion.",
                "Matador ha confermato tutte le eliminazioni.",
            )
        } else {
            tr(
                "Stopped at the first unconfirmed deletion. Check this channel before trying again.",
                "Mi sono fermata alla prima eliminazione non confermata. Controlla il canale prima di riprovare.",
            )
        };
        Ok(ui::note(
            &format!(
                "{}: {deleted}/{}",
                tr("Confirmed", "Eliminazioni confermate"),
                selection.targets.len()
            ),
            detail,
        )
        .update())
    }

    async fn recent(&self, channel: &MatadorId, count: usize) -> Result<(Vec<MatadorId>, usize)> {
        let scope = self.client.channel(channel);
        let (messages, pins) = tokio::try_join!(
            self.client.messages(channel, MessagePage::Latest),
            scope.pins()
        )?;
        if messages
            .iter()
            .chain(&pins)
            .any(|m| m.id.as_str().starts_with('0'))
        {
            return Err(torero::Error::InvalidInput("ambiguous message ID"));
        }
        let pinned: HashSet<_> = pins.into_iter().map(|m| m.id).collect();
        let mut recent: Vec<_> = messages.into_iter().map(|m| m.id).collect();
        recent.sort_unstable_by(|a, b| {
            b.as_str()
                .len()
                .cmp(&a.as_str().len())
                .then_with(|| b.as_str().cmp(a.as_str()))
        });
        if recent.windows(2).any(|pair| pair[0] == pair[1]) {
            return Err(torero::Error::InvalidInput("duplicate message ID"));
        }
        // ID order is only a candidate. Matador's cursor must agree on the exact window.
        recent.truncate(count);
        if let Some((oldest, newer)) = recent.split_last() {
            let after = self
                .client
                .messages(channel, MessagePage::After(oldest.clone()))
                .await?;
            let actual: HashSet<_> = after.iter().map(|m| &m.id).collect();
            if after.len() != newer.len() || !newer.iter().all(|id| actual.contains(id)) {
                return Err(torero::Error::InvalidInput("recent message window changed"));
            }
        }
        let window = recent.len();
        recent.retain(|id| !pinned.contains(id));
        Ok((recent, window))
    }
}
