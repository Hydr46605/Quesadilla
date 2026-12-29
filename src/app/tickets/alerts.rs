use std::sync::Arc;
use std::time::Duration;

use sqlx::{AnyPool, Result};
use tokio::sync::mpsc;
use tokio::time::timeout;
use torero::ids::MatadorId;
use torero::messages::MessagePayload;
use torero::{Client, Reply};

use super::{Desk, Scope, Ticket, Tickets, session};
use crate::app::language::tr;
use crate::app::ui;
use crate::config::ServerSettings;

struct Alert {
    actor: Scope,
    requester: Option<String>,
    text: &'static str,
}

pub(super) struct Alerts(mpsc::Sender<Alert>);

impl Alerts {
    pub fn start(pool: AnyPool, settings: Arc<ServerSettings>, client: Client) -> Self {
        let (sender, mut receiver) = mpsc::channel::<Alert>(32);
        tokio::spawn(async move {
            let tickets = Tickets(pool);
            while let Some(alert) = receiver.recv().await {
                if !matches!(
                    timeout(
                        Duration::from_secs(12),
                        alert.deliver(&tickets, &settings, &client)
                    )
                    .await,
                    Ok(Ok(()))
                ) {
                    tracing::warn!("ticket notification unavailable");
                }
            }
        });
        Self(sender)
    }

    pub fn notify(&self, actor: &Scope, ticket: Option<&Ticket>) {
        let requester = ticket
            .filter(|t| !t.requester(actor))
            .map(|t| t.requester.clone());
        let text = tr(
            "Ticket update. Open /ticket in the original server.",
            "Ci sono novità. Apri /ticket nel server in cui hai ricevuto assistenza.",
        );
        if self
            .0
            .try_send(Alert {
                actor: actor.clone(),
                requester,
                text,
            })
            .is_err()
        {
            tracing::warn!("ticket alert queue full");
        }
    }
}

impl Alert {
    async fn deliver(
        &self,
        tickets: &Tickets,
        settings: &ServerSettings,
        client: &Client,
    ) -> Result<()> {
        let server = self.actor.server.as_str();
        let people = if let Some(person) = &self.requester {
            vec![person.clone()]
        } else {
            let mut people = tickets.template(&self.actor).await?.agents;
            people.extend(settings.admins.assignees(&self.actor.server));
            people.sort();
            people.dedup();
            people
        };
        for person in people {
            if person == self.actor.person.as_str() {
                continue;
            }
            let Ok(id) = MatadorId::parse(&person) else {
                continue;
            };
            // Reserve the cooldown across listeners before opening a DM, including on ambiguous errors.
            let changed = sqlx::query(
                "UPDATE ticket_alerts SET last_sent=$1
                WHERE server_id=$2 AND person=$3 AND enabled=1 AND last_sent<=$4",
            )
            .bind(session::now())
            .bind(server)
            .bind(&person)
            .bind(session::now() - 60)
            .execute(&tickets.0)
            .await?;
            if changed.rows_affected() == 0 {
                continue;
            }
            let send = async {
                let dm = client.open_dm(&[id]).await?;
                client
                    .send_message(&dm, &MessagePayload::new(self.text).without_previews())
                    .await
            };
            if !matches!(timeout(Duration::from_secs(3), send).await, Ok(Ok(()))) {
                tracing::warn!("ticket DM not confirmed");
            }
        }
        Ok(())
    }
}

impl Desk {
    pub async fn alerts_view(&self, scope: &Scope, args: &[&str]) -> Result<Reply> {
        let (server, person) = (scope.server.as_str(), scope.person.as_str());
        let pool = &self.tickets.0;
        if let [version] = args {
            let Ok(rev) = version.parse::<i64>() else {
                return Ok(session::stale());
            };
            let result = if rev == 0 {
                sqlx::query(
                    "INSERT INTO ticket_alerts(server_id,person,enabled,revision)
                    VALUES ($1,$2,1,1) ON CONFLICT DO NOTHING",
                )
                .bind(server)
                .bind(person)
                .execute(pool)
                .await?
            } else {
                sqlx::query(
                    "UPDATE ticket_alerts SET enabled=1-enabled,revision=revision+1
                    WHERE server_id=$1 AND person=$2 AND revision=$3",
                )
                .bind(server)
                .bind(person)
                .bind(rev)
                .execute(pool)
                .await?
            };
            if result.rows_affected() != 1 {
                return Ok(session::stale());
            }
        }
        let (flag, rev) = sqlx::query_as::<_, (i64, i64)>(
            "SELECT enabled,revision FROM ticket_alerts WHERE server_id=$1 AND person=$2",
        )
        .bind(server)
        .bind(person)
        .fetch_optional(pool)
        .await?
        .unwrap_or((0, 0));
        let (title, action) = if flag == 1 {
            (
                tr("Ticket DMs on", "Notifiche attive"),
                tr("Turn off", "Disattiva"),
            )
        } else {
            (
                tr("Ticket DMs off", "Notifiche disattivate"),
                tr("Turn on DMs", "Attiva messaggi diretti"),
            )
        };
        let text = tr(
            "Get a private reminder for ticket updates, including staff requests if you are an operator. No names or ticket text. At most once a minute. Check /ticket if DMs are unavailable.",
            "Ricevi un messaggio diretto per gli aggiornamenti, anche per la coda se sei operatore. Nessun nome o testo dei ticket. Al massimo un avviso al minuto. Se non arriva, controlla /ticket.",
        );
        Ok(ui::note(title, text)
            .with_button(ui::primary(&format!("desk:alerts:{rev}"), action))
            .with_button(ui::button("desk", tr("My tickets", "I miei ticket"))))
    }
}
