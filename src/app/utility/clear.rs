use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::Mutex;
use tokio::time::{Instant, timeout, timeout_at};
use torero::commands::PermissionMask;
use torero::components::Card;
use torero::ids::{MatadorId, ServerId};
use torero::messages::MessagePage;
use torero::{Client, Context, Reply, Result};

use crate::app::greetings::{ClearPolicy, Store};
use crate::app::language::tr;
use crate::app::ui;
use crate::config::ServerSettings;

const MAX_PENDING: usize = 128;
const EXPIRY: Duration = Duration::from_secs(30);
const BUDGET: Duration = Duration::from_millis(2200);

struct Selection {
    person: MatadorId,
    nonce: MatadorId,
    expires: Instant,
    policy: ClearPolicy,
    targets: Vec<MatadorId>,
}

pub(super) struct Cleanup {
    settings: Arc<ServerSettings>,
    store: Store,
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
    pub(super) fn new(settings: Arc<ServerSettings>, store: Store, client: Client) -> Self {
        Self {
            settings,
            store,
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
        let permitted = ids.permissions.is_some_and(|p| {
            p.contains(PermissionMask::ADMINISTRATOR)
                || p.contains(PermissionMask::MANAGE_MESSAGES | PermissionMask::READ_HISTORY)
        });
        if !permitted
            || !self.settings.admins.permits(ids)
            || !self
                .settings
                .admins
                .directory
                .server(server)
                .is_some_and(|s| s.text_channels().contains_key(channel))
        {
            return Ok(refusal(tr(
                "I couldn't verify admin access and message permissions in this channel.",
                "Non posso verificare che tu abbia accesso alla gestione dei messaggi in questo canale.",
            )));
        }
        let deadline = Instant::now() + BUDGET;
        let Ok(Ok(policy)) =
            timeout(Duration::from_millis(400), self.store.clear_policy(server)).await
        else {
            return Ok(refusal(tr(
                "I couldn't verify the server settings.",
                "Non riesco a verificare le impostazioni del server.",
            )));
        };
        if !policy.enabled {
            return Ok(refusal(tr(
                "Enable /clear in /setup > Utility first.",
                "Prima abilita /clear da /setup → Strumenti.",
            )));
        }
        let key = (server.clone(), channel.clone());
        if ctx.is_command() {
            let Some(n) = ctx
                .number_option("count")
                .filter(|n| (1.0..=10.0).contains(n) && n.fract() == 0.0)
            else {
                return Ok(refusal(tr(
                    "Enter a whole number from 1 to 10.",
                    "Inserisci un numero intero da 1 a 10.",
                )));
            };
            let Ok(Ok(targets)) = timeout_at(deadline, self.recent(channel, n as usize)).await
            else {
                return Ok(refusal(tr(
                    "I couldn't check recent messages and pins.",
                    "Non riesco a controllare la cronologia e i messaggi fissati.",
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
            let card=Card::new()
                .title(format!("{}: {}",tr("Messages to delete","Messaggi da eliminare"),targets.len()))
                .text(tr("Only the listed IDs in this channel will be deleted. Pins are excluded. This cannot be undone. Confirm within 30 seconds.",
                    "Eliminerò solo i messaggi di questo canale con gli ID indicati. Escludo quelli fissati. Non potrai recuperarli. Conferma entro 30 secondi."))
                .field(tr("Channel ID","ID canale"),channel.as_str())
                .field("ID",targets.iter().map(MatadorId::as_str).collect::<Vec<_>>().join("\n"));
            pending.insert(
                key,
                Selection {
                    person: person.clone(),
                    nonce: nonce.clone(),
                    expires: Instant::now() + EXPIRY,
                    policy,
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
        if selection.expires <= Instant::now() || selection.policy != policy {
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
            || !matches!(timeout_at(deadline,self.store.clear_policy(server)).await,Ok(Ok(current)) if current==selection.policy)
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

    async fn recent(&self, channel: &MatadorId, count: usize) -> Result<Vec<MatadorId>> {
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
        // Limit the window before excluding pins: never reach further back to fill it.
        recent.truncate(count);
        recent.retain(|id| !pinned.contains(id));
        Ok(recent)
    }
}
