use std::sync::Arc;
use std::time::Duration;

use tokio::sync::{mpsc, oneshot};
use tokio::time::{Instant, timeout};
use torero::events::InteractionContextIds;
use torero::ids::ServerId;
use torero::{Client, Error};

use super::Store;
use crate::app::icon::Icon;
use crate::app::language::tr;
use crate::config::ServerSettings;

#[derive(Debug, PartialEq)]
pub(super) enum Outcome {
    Complete {
        added: usize,
        skipped: usize,
    },
    NoDirectory,
    Denied,
    Rejected {
        name: &'static str,
        status: u16,
        added: usize,
    },
    Unconfirmed,
    Interrupted,
}

impl Outcome {
    pub fn message(&self) -> String {
        match self {
            Self::NoDirectory => {
                tr("I can't check this server's emoji right now. Try Icons only in /setup after I reconnect.","Non riesco a leggere le emoji del server. Dopo la riconnessione riprova da /setup > Solo icone.")
            }
            Self::Denied => {
                tr("Check your admin access and my permission to add emoji, then try Icons only in /setup.","Controlla il tuo accesso e il mio permesso di aggiungere emoji. Riprova da /setup > Solo icone.")
            }
            Self::Rejected {name, status, added} => {
                let advice = match status {
                    403 => tr("Check my permission to add server emoji.","Verifica che possa aggiungere emoji al server."),
                    409 => tr("Check for a matching name in server emoji.","Controlla se esiste già un'emoji con questo nome."),
                    429 => tr("Give Matador a moment before trying again.","Aspetta un momento prima di riprovare."),
                    400 | 422 => tr("Check the emoji name, image limits and free slots.","Controlla il nome, le dimensioni e gli spazi liberi per le emoji."),
                    _ => tr("Check my access to this server.","Controlla il mio accesso al server.")
                };
                return format!("{} {added}. {} {name} (HTTP {status}). {advice}",tr("Added:","Aggiunte:"),tr("Matador declined","Matador ha rifiutato"));
            }
            Self::Unconfirmed => {
                tr("I couldn't confirm an emoji. Check your server emoji before trying again. I won't repeat an uncertain request.","Matador non ha confermato la creazione. Controlla le emoji del server. Non ripeterò la richiesta incerta.")
            }
            Self::Interrupted => {
                tr("I couldn't finish. Check your server emoji, then reopen /setup. Confirmed icons won't be added twice.","Installazione interrotta. Controlla le emoji e riapri /setup. Non duplicherò le icone confermate.")
            }
            Self::Complete { .. } => tr("Icon setup complete.","Installazione completata."),
        }.to_owned()
    }
}

struct Job {
    ids: InteractionContextIds,
    created: Instant,
    reply: oneshot::Sender<Outcome>,
}

pub(super) struct Queue(mpsc::Sender<Job>);

impl Queue {
    pub fn start(&self, ids: InteractionContextIds) -> Result<oneshot::Receiver<Outcome>, ()> {
        let (reply, result) = oneshot::channel();
        self.0
            .try_send(Job {
                ids,
                created: Instant::now(),
                reply,
            })
            .map_err(|_| ())?;
        Ok(result)
    }
}

pub(crate) struct Installer {
    store: Store,
    settings: Arc<ServerSettings>,
    jobs: mpsc::Receiver<Job>,
}

impl Installer {
    pub(super) fn new(store: Store, settings: Arc<ServerSettings>) -> (Queue, Self) {
        let (sender, jobs) = mpsc::channel(4);
        (
            Queue(sender),
            Self {
                store,
                settings,
                jobs,
            },
        )
    }

    // Only this worker performs remote writes. A slow upload never holds up the gateway.
    pub(crate) async fn run(mut self, client: &Client) {
        while let Some(job) = self.jobs.recv().await {
            let result = if job.created.elapsed() > Duration::from_secs(15) {
                Outcome::Interrupted
            } else {
                timeout(Duration::from_secs(20), self.install(client, &job.ids))
                    .await
                    .unwrap_or(Outcome::Interrupted)
            };
            let _ = job.reply.send(result);
        }
    }

    fn occupied(&self, server: &ServerId, name: &str) -> Option<bool> {
        let current = self.settings.admins.directory.server(server)?;
        Some(
            current
                .emoji_names()?
                .iter()
                .any(|s| s.eq_ignore_ascii_case(name)),
        )
    }

    async fn install(&self, client: &Client, ids: &InteractionContextIds) -> Outcome {
        let Some(server) = ids.server_id.as_ref() else {
            return Outcome::Denied;
        };
        let mut added = 0;
        for &icon in Icon::ALL {
            let name = icon.name();
            if !self.settings.admins.permits(ids) {
                return Outcome::Denied;
            }
            let Ok(state) = self.store.icon_state(server, name).await else {
                return Outcome::Interrupted;
            };
            if state.as_deref() == Some("added") {
                continue;
            }
            match self.occupied(server, name) {
                Some(true) => continue,
                None => return Outcome::NoDirectory,
                Some(false) if state.as_deref() == Some("pending") => return Outcome::Unconfirmed,
                Some(false) => {}
            }
            let Ok(media) = client.upload_avatar(icon.png().to_vec()).await else {
                return Outcome::Interrupted;
            };
            if !self.settings.admins.permits(ids) {
                return Outcome::Denied;
            }
            match self.occupied(server, name) {
                Some(true) => continue,
                None => return Outcome::NoDirectory,
                Some(false) => {}
            }
            match self.store.claim_icon(server, name).await {
                Ok(true) => {}
                Ok(false) => return Outcome::Unconfirmed,
                Err(_) => return Outcome::Interrupted,
            }
            let result = client.server(server).add_emoji(name, &media).await;
            let refusal = match result {
                Ok(()) => None,
                Err(Error::MatadorApi {
                    status: status @ (400 | 401 | 403 | 404 | 409 | 422 | 429),
                    ..
                }) => Some(status),
                Err(_) => return Outcome::Unconfirmed,
            };
            if self
                .store
                .finish_icon(server, name, refusal.is_none())
                .await
                .is_err()
            {
                return Outcome::Unconfirmed;
            }
            if let Some(status) = refusal {
                return Outcome::Rejected {
                    name,
                    status,
                    added,
                };
            }
            added += 1;
        }
        Outcome::Complete {
            added,
            skipped: Icon::ALL.len() - added,
        }
    }
}
