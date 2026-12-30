use std::sync::OnceLock;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use sqlx::AnyPool;
use tokio::sync::mpsc;
use tokio::time::timeout;
use torero::components::Card;
use torero::ids::{MatadorId, ServerId};
use torero::messages::MessagePayload;
use torero::{Client, ServerCache};

use super::language::{Language, tr};
use super::session::Scope;

#[derive(Clone, Copy)]
#[repr(u8)]
pub(super) enum Event {
    Join = 0,
    Leave = 1,
    Warning = 2,
    Kick = 3,
    Ban = 4,
    Unban = 5,
    Add = 6,
    Remove = 7,
    Verified = 8,
    Failed = 9,
    Raid = 10,
    Lock = 11,
    Access = 12,
    Ticket = 13,
}

impl Event {
    pub const ALL: [Self; 14] = [
        Self::Join,
        Self::Leave,
        Self::Warning,
        Self::Kick,
        Self::Ban,
        Self::Unban,
        Self::Add,
        Self::Remove,
        Self::Verified,
        Self::Failed,
        Self::Raid,
        Self::Lock,
        Self::Access,
        Self::Ticket,
    ];

    pub fn bit(self) -> i64 {
        1 << self as u8
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Join => tr("On join", "Ingressi"),
            Self::Leave => tr("On leave", "Uscite"),
            Self::Warning => tr("Warnings", "Avvisi"),
            Self::Kick => tr("Kick", "Espulsioni"),
            Self::Ban => tr("Ban", "Ban"),
            Self::Unban => tr("Unban", "Revoche ban"),
            Self::Add => tr("Role added", "Ruolo assegnato"),
            Self::Remove => tr("Role removed", "Ruolo rimosso"),
            Self::Verified => tr("Verification", "Verifica"),
            Self::Failed => tr("Failed verification", "Verifica fallita"),
            Self::Raid => "Anti-raid",
            Self::Lock => "Lockdown",
            Self::Access => tr("Role → action", "Ruolo → azione"),
            Self::Ticket => tr("Ticket channels", "Canali ticket"),
        }
    }
}

/// Confirmed ticket-channel transitions worth logging. Actor `None` means
/// the transition was automatic; subject, notes, reasons and content never
/// enter the queue.
#[derive(Clone, Copy)]
pub(in crate::app) enum TicketEvent {
    Opened,
    Claimed,
    Released,
    Closed,
    Reopened,
    Archived,
    Deleted,
}

impl TicketEvent {
    fn label(self) -> &'static str {
        match self {
            Self::Opened => tr("Ticket opened", "Ticket aperto"),
            Self::Claimed => tr("Ticket claimed", "Ticket preso in carico"),
            Self::Released => tr("Ticket released", "Ticket rilasciato"),
            Self::Closed => tr("Ticket closed", "Ticket chiuso"),
            Self::Reopened => tr("Ticket reopened", "Ticket riaperto"),
            Self::Archived => tr("Ticket archived", "Ticket archiviato"),
            Self::Deleted => tr("Channel deleted", "Canale eliminato"),
        }
    }
}

pub(super) fn timestamp() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_micros() as i64
}

// No free-form text: reasons, codes, names and ticket bodies never enter the queue.
struct Notice {
    server: ServerId,
    kind: Event,
    actor: Option<MatadorId>,
    target: Option<MatadorId>,
    action: &'static str,
    detail: Option<(i64, i64)>,
    role: Option<MatadorId>,
    ticket: Option<(TicketEvent, i64)>,
    created: i64,
}

#[derive(Default)]
pub(crate) struct Logbook(OnceLock<mpsc::Sender<Notice>>);

impl Logbook {
    pub(super) fn start(&self, pool: AnyPool, directory: ServerCache, client: Client) {
        let (tx, mut rx) = mpsc::channel::<Notice>(128);
        self.0.set(tx).expect("one log queue per listener");
        tokio::spawn(async move {
            while let Some(notice) = rx.recv().await {
                if !matches!(
                    timeout(
                        Duration::from_secs(10),
                        notice.deliver(&pool, &directory, &client)
                    )
                    .await,
                    Ok(Ok(()))
                ) {
                    tracing::warn!("log notification unavailable");
                }
            }
        });
    }

    pub(super) fn staff(
        &self,
        scope: &Scope,
        kind: Event,
        target: Option<&MatadorId>,
        action: &'static str,
    ) {
        self.send(&scope.server, kind, Some(&scope.person), target, action);
    }

    pub(super) fn send(
        &self,
        server: &ServerId,
        kind: Event,
        actor: Option<&MatadorId>,
        target: Option<&MatadorId>,
        action: &'static str,
    ) {
        self.post(Notice {
            server: server.clone(),
            kind,
            actor: actor.cloned(),
            target: target.cloned(),
            action,
            detail: None,
            role: None,
            ticket: None,
            created: timestamp(),
        });
    }

    /// Extra bounded numeric context: the distinct join count and the
    /// configured threshold behind an anti-raid pause.
    pub(super) fn send_count(
        &self,
        server: &ServerId,
        kind: Event,
        action: &'static str,
        count: i64,
        threshold: i64,
    ) {
        self.post(Notice {
            server: server.clone(),
            kind,
            actor: None,
            target: None,
            action,
            detail: Some((count, threshold)),
            role: None,
            ticket: None,
            created: timestamp(),
        });
    }

    /// Batch moderation carry the role the action applied to, so the log can
    /// name the moderator, the member and the role separately.
    pub(super) fn staff_mass(
        &self,
        scope: &Scope,
        kind: Event,
        target: &MatadorId,
        role: Option<&MatadorId>,
    ) {
        self.post(Notice {
            server: scope.server.clone(),
            kind,
            actor: Some(scope.person.clone()),
            target: Some(target.clone()),
            action: "mass",
            detail: None,
            role: role.cloned(),
            ticket: None,
            created: timestamp(),
        });
    }

    /// Ticket-channel events are logged only after the state change is
    /// confirmed; they carry the case number, never subject or content.
    pub(in crate::app) fn ticket(
        &self,
        server: &ServerId,
        actor: Option<&MatadorId>,
        number: i64,
        event: TicketEvent,
    ) {
        self.post(Notice {
            server: server.clone(),
            kind: Event::Ticket,
            actor: actor.cloned(),
            target: None,
            action: "",
            detail: None,
            role: None,
            ticket: Some((event, number)),
            created: timestamp(),
        });
    }

    fn post(&self, notice: Notice) {
        if let Some(queue) = self.0.get()
            && queue.try_send(notice).is_err()
        {
            tracing::warn!("log queue unavailable");
        }
    }
}

impl Notice {
    /// Localized title, bounded context line and field labels. Numeric IDs
    /// only: names, reasons, codes and free text never appear here.
    fn render(&self) -> (String, String, &'static str, &'static str) {
        let member = tr("Member", "Membro");
        let moderator = tr("Moderator", "Moderatore");
        let role = tr("Role", "Ruolo");
        if let Some((event, number)) = self.ticket {
            let actor = match event {
                TicketEvent::Opened => member,
                TicketEvent::Closed => tr("Closed by", "Chiuso da"),
                _ if self.actor.is_none() => tr("Automatic", "Automatico"),
                _ => tr("Staff", "Staff"),
            };
            return (event.label().into(), format!("#{number}"), actor, member);
        }
        let batch = || {
            if self.action == "mass" {
                format!(
                    "\n{}",
                    tr("Part of a batch action.", "Parte di un'azione multipla.")
                )
            } else {
                String::new()
            }
        };
        match (self.kind, self.action) {
            (Event::Join, _) => (
                tr("Member joined", "Membro entrato").into(),
                tr("Joined the server.", "È entrato nel server.").into(),
                member,
                member,
            ),
            (Event::Leave, _) => (
                tr("Member left", "Membro uscito").into(),
                tr("Left the server.", "È uscito dal server.").into(),
                member,
                member,
            ),
            (Event::Warning, "warn.revoke") => (
                tr("Warning revoked", "Avviso revocato").into(),
                tr("One warning removed.", "Un avviso rimosso.").into(),
                moderator,
                member,
            ),
            (Event::Warning, _) => (
                tr("Warning issued", "Avviso assegnato").into(),
                tr("One warning recorded.", "Un avviso registrato.").into(),
                moderator,
                member,
            ),
            (Event::Kick, _) => (
                tr("Kick", "Espulsione").into(),
                format!("{}{}", tr("Removed from the server.", "Rimosso dal server."), batch()),
                moderator,
                member,
            ),
            (Event::Ban, _) => (
                tr("Ban", "Ban").into(),
                format!("{}{}", tr("Banned from the server.", "Bannato dal server."), batch()),
                moderator,
                member,
            ),
            (Event::Unban, _) => (
                tr("Unban", "Revoca ban").into(),
                format!("{}{}", tr("Ban revoked.", "Ban revocato."), batch()),
                moderator,
                member,
            ),
            (Event::Add, "join") | (Event::Remove, "join") => (
                self.kind.label().into(),
                tr("Automatic assignment on join.", "Assegnazione automatica all'ingresso.").into(),
                member,
                role,
            ),
            (Event::Add, "mass") | (Event::Remove, "mass") => (
                self.kind.label().into(),
                format!(
                    "{}{}",
                    tr("Role changed by moderation.", "Ruolo modificato dalla moderazione."),
                    batch()
                ),
                moderator,
                member,
            ),
            (Event::Add, _) | (Event::Remove, _) => (
                self.kind.label().into(),
                format!(
                    "{}{}",
                    tr("Chosen through the role picker.", "Scelto dal pannello dei ruoli."),
                    batch()
                ),
                member,
                role,
            ),
            (Event::Verified, _) => (
                tr("Verification passed", "Verifica superata").into(),
                tr("CAPTCHA answered correctly.", "Codice inserito correttamente.").into(),
                member,
                role,
            ),
            (Event::Failed, "verify.refused") => (
                tr("Verification failed", "Verifica fallita").into(),
                tr("Wrong or expired code.", "Codice errato o scaduto.").into(),
                member,
                role,
            ),
            (Event::Failed, "blocked") => (
                tr("Verification failed", "Verifica fallita").into(),
                tr(
                    "Verification paused or role changed.",
                    "Verifica in pausa o ruolo modificato."
                )
                .into(),
                member,
                role,
            ),
            (Event::Failed, "refused") => (
                tr("Verification failed", "Verifica fallita").into(),
                tr("Role grant refused.", "Assegnazione del ruolo rifiutata.").into(),
                member,
                role,
            ),
            (Event::Failed, _) => (
                tr("Verification failed", "Verifica fallita").into(),
                tr("Grant outcome unconfirmed.", "Esito dell'assegnazione non confermato.").into(),
                member,
                role,
            ),
            (Event::Raid, "raid.threshold") => (
                "Anti-raid".into(),
                tr("Join threshold updated.", "Soglia di ingresso aggiornata.").into(),
                moderator,
                member,
            ),
            (Event::Raid, _) => (
                "Anti-raid".into(),
                match self.detail {
                    Some((count, threshold)) => format!(
                        "{} / {} · 20 s\n{}",
                        count,
                        threshold,
                        tr(
                            "Greetings, new tickets and role grants paused for 5 minutes.",
                            "Saluti, nuovi ticket e assegnazioni di ruoli in pausa per 5 minuti."
                        )
                    ),
                    None => tr(
                        "Distinct joins over 20 s crossed the threshold; verification paused for 5 minutes.",
                        "Ingressi distinti in 20 s oltre la soglia; verifica in pausa per 5 minuti."
                    )
                    .into(),
                },
                member,
                member,
            ),
            (Event::Lock, "unlock") => (
                "Lockdown".into(),
                tr("Restrictions lifted.", "Restrizioni revocate.").into(),
                moderator,
                role,
            ),
            (Event::Lock, _) => (
                "Lockdown".into(),
                tr("Community roles restricted.", "Ruoli della community limitati.").into(),
                moderator,
                role,
            ),
            (Event::Access, "revoke") => (
                self.kind.label().into(),
                tr("Power revoked.", "Potere revocato.").into(),
                moderator,
                role,
            ),
            (Event::Access, _) => (
                self.kind.label().into(),
                tr("Power granted.", "Potere assegnato.").into(),
                moderator,
                role,
            ),
            _ => (
                self.kind.label().into(),
                self.kind.label().into(),
                moderator,
                member,
            ),
        }
    }

    async fn deliver(
        &self,
        pool: &AnyPool,
        directory: &ServerCache,
        client: &Client,
    ) -> sqlx::Result<()> {
        let server = self.server.as_str();
        let channels = sqlx::query_as::<_, (String, String, i64)>(
            "SELECT channel_id,owner_id,revision FROM log_channels WHERE server_id=$1
             AND ((events + ticket_events * 8192) & CAST($2 AS BIGINT))<>0 AND changed_at<=$3",
        )
        .bind(server)
        .bind(self.kind.bit())
        .bind(self.created)
        .fetch_all(pool)
        .await?;
        if channels.is_empty() {
            return Ok(());
        }
        let lang = sqlx::query_scalar::<_, String>(
            "SELECT language FROM server_language WHERE server_id=$1",
        )
        .bind(server)
        .fetch_optional(pool)
        .await?
        .as_deref()
        .and_then(Language::parse)
        .unwrap_or_default();
        let payload = lang
            .scope(async {
                let (title, text, actor_label, target_label) = self.render();
                let secs = self.created / 1_000_000;
                let mut card = Card::new().title(title).text(text).footer(format!(
                    "{:02}:{:02}:{:02} UTC",
                    (secs / 3600) % 24,
                    (secs / 60) % 60,
                    secs % 60
                ));
                if let Some(actor) = &self.actor {
                    card = card.field(actor_label, actor.as_str());
                } else if matches!(self.kind, Event::Ticket) {
                    // Actor None means the transition was automatic: the bot
                    // itself is the actor, never an implied staff member.
                    card = card.field(actor_label, "Quesadilla");
                }
                if let Some(target) = &self.target {
                    card = card.field(target_label, target.as_str());
                }
                if let Some(role) = &self.role {
                    card = card.field(tr("Role", "Ruolo"), role.as_str());
                }
                MessagePayload::default().without_previews().with_card(card)
            })
            .await;
        for (id, owner, revision) in channels {
            let Ok(channel) = MatadorId::parse(&id) else {
                continue;
            };
            let current = sqlx::query_scalar::<_, i64>(
                "SELECT revision FROM log_channels WHERE server_id=$1 AND channel_id=$2",
            )
            .bind(server)
            .bind(&id)
            .fetch_optional(pool)
            .await?;
            if current != Some(revision)
                || !directory.server(&self.server).is_some_and(|s| {
                    s.owner_id().is_some_and(|o| o.as_str() == owner)
                        && s.text_channels().contains_key(&channel)
                })
            {
                continue;
            }
            if !matches!(
                timeout(
                    Duration::from_secs(2),
                    client.send_message(&channel, &payload)
                )
                .await,
                Ok(Ok(()))
            ) {
                tracing::warn!("log channel unavailable; not retrying");
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn notice(kind: Event, action: &'static str) -> Notice {
        Notice {
            server: ServerId::parse("10").unwrap(),
            kind,
            actor: Some(MatadorId::parse("11").unwrap()),
            target: Some(MatadorId::parse("12").unwrap()),
            action,
            detail: None,
            role: None,
            ticket: None,
            created: 1_700_000_000_000_000,
        }
    }

    #[test]
    fn titles_are_localized_labels_never_raw_action_codes() {
        for (kind, action) in [
            (Event::Kick, "kick"),
            (Event::Kick, "mass"),
            (Event::Warning, "warn.grant"),
            (Event::Warning, "warn.revoke"),
            (Event::Failed, "verify.refused"),
            (Event::Failed, "blocked"),
            (Event::Failed, "refused"),
            (Event::Failed, "unknown"),
            (Event::Verified, "ok"),
            (Event::Raid, "anti-raid.pause"),
            (Event::Raid, "raid.threshold"),
            (Event::Lock, "lock"),
            (Event::Lock, "unlock"),
            (Event::Access, "grant"),
            (Event::Access, "revoke"),
            (Event::Join, "member.join"),
            (Event::Leave, "member.leave"),
            (Event::Add, "join"),
            (Event::Remove, "leave"),
        ] {
            let (title, text, _, _) = notice(kind, action).render();
            assert!(!title.is_empty() && !text.is_empty(), "{action}");
            for bad in [
                "verify.refused",
                "warn.grant",
                "warn.revoke",
                "anti-raid",
                "raid.threshold",
            ] {
                assert!(
                    !title.contains(bad) && !text.contains(bad),
                    "{action}: {title} / {text}"
                );
            }
        }
    }

    #[test]
    fn batch_actions_say_so_and_mass_kick_shows_member_labels() {
        let (_, text, actor, target) = notice(Event::Ban, "mass").render();
        assert!(text.contains("batch action"), "{text}");
        assert_eq!(actor, "Moderator");
        assert_eq!(target, "Member");
    }

    #[test]
    fn raid_pause_includes_the_distinct_join_count() {
        let mut n = notice(Event::Raid, "anti-raid.pause");
        n.detail = Some((7, 5));
        let (_, text, _, _) = n.render();
        assert!(text.contains("7 / 5 · 20 s"), "{text}");
        assert!(text.contains("paused for 5 minutes"), "{text}");
    }

    #[test]
    fn automatic_and_self_service_roles_are_distinguished() {
        let (_, automatic, _, _) = notice(Event::Add, "join").render();
        assert!(automatic.contains("Automatic"), "{automatic}");
        let (_, chosen, _, _) = notice(Event::Add, "add").render();
        assert!(!chosen.contains("Automatic"), "{chosen}");
    }

    #[test]
    fn ticket_events_render_the_number_without_subject_or_content() {
        for event in [
            TicketEvent::Opened,
            TicketEvent::Claimed,
            TicketEvent::Released,
            TicketEvent::Closed,
            TicketEvent::Reopened,
            TicketEvent::Archived,
            TicketEvent::Deleted,
        ] {
            let mut n = notice(Event::Ticket, "");
            n.ticket = Some((event, 42));
            let (title, text, _, _) = n.render();
            assert!(!title.is_empty(), "{title}");
            assert_eq!(text, "#42");
        }
        let mut n = notice(Event::Ticket, "");
        n.ticket = Some((TicketEvent::Opened, 3));
        let (_, _, actor, _) = n.render();
        assert_eq!(actor, "Member");
        n.ticket = Some((TicketEvent::Closed, 3));
        let (_, _, actor, _) = n.render();
        assert_eq!(actor, "Closed by");
        n.actor = None;
        n.ticket = Some((TicketEvent::Deleted, 3));
        let (_, _, actor, _) = n.render();
        assert_eq!(actor, "Automatic");
    }

    #[test]
    fn mass_role_changes_label_moderator_member_and_carry_the_role() {
        let mut n = notice(Event::Add, "mass");
        n.role = Some(MatadorId::parse("55").unwrap());
        let (_, text, actor, target) = n.render();
        assert!(text.contains("batch action"), "{text}");
        assert_eq!(actor, "Moderator");
        assert_eq!(target, "Member");
    }

    #[test]
    fn event_bits_keep_ticket_outside_the_legacy_mask() {
        assert_eq!(Event::Ticket.bit(), 8192);
        assert_eq!(Event::ALL.len(), 14);
        for event in Event::ALL {
            if event as u8 != 13 {
                assert!(event.bit() <= 4096, "legacy mask holds bits 0-12");
            }
        }
    }

    #[tokio::test]
    async fn ticket_route_delivers_once_to_the_right_channel_without_private_data() {
        use futures_util::{SinkExt, StreamExt};
        use tokio::net::TcpListener;
        use tokio_tungstenite::accept_async;
        use tokio_tungstenite::tungstenite::Message as WsMessage;
        use torero::{BotToken, Gateway};
        use wiremock::matchers::{method, path};
        use wiremock::{Mock, MockServer, ResponseTemplate};

        let api = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/api/v1/channels/500/messages"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(serde_json::json!({"id":"600","channel_id":"500"})),
            )
            .expect(1)
            .mount(&api)
            .await;

        // The directory evidence: owner 20, text channels 500 and 501.
        let settings = std::sync::Arc::new(
            crate::config::AppConfig::parse(crate::config::EnvironmentValues {
                token: Some("fixture"),
                config_admins: Some("10:20"),
                base_url: Some(&api.uri()),
                ..Default::default()
            })
            .unwrap()
            .servers
            .unwrap(),
        );
        let directory = settings.admins.directory.clone();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let gateway =
            Gateway::with_origin(url.parse().unwrap(), BotToken::parse("fixture").unwrap())
                .unwrap()
                .with_server_cache(directory.clone())
                .with_server_snapshots();
        tokio::spawn(async move {
            let _ = gateway.listen(|_| async {}).await;
        });
        tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let mut socket = accept_async(stream).await.unwrap();
            let ready = r#"{"t":"READY","d":{"me":{"id":"77"},"servers":[{"id":"10","name":"Fixture","owner_id":"20",
"channels":[
{"id":"500","server_id":"10","name":"log","kind":"text"},
{"id":"501","server_id":"10","name":"other","kind":"text"}],
"roles":[{"id":"10","server_id":"10","name":"everyone","permissions":"1024"}],
"members":[{"user":{"id":"77","bot":true},"server_id":"10","roles":[]}]}]}}"#;
            let _ = socket.send(WsMessage::text(ready)).await;
            while socket.next().await.is_some() {}
        });
        tokio::time::sleep(Duration::from_millis(400)).await;

        let pool = crate::app::greetings::store::Store::open("sqlite::memory:")
            .await
            .unwrap()
            .pool();
        // A ticket-only route: legacy events zero, ticket bit in its own column.
        sqlx::query(
            "INSERT INTO log_channels(server_id,channel_id,owner_id,events,ticket_events,revision,changed_at)
            VALUES('10','500','20',0,1,1,0)",
        )
        .execute(&pool)
        .await
        .unwrap();
        // An inactive route on the neighbor channel must never receive ticket events.
        sqlx::query(
            "INSERT INTO log_channels(server_id,channel_id,owner_id,events,ticket_events,revision,changed_at)
            VALUES('10','501','20',2,0,1,0)",
        )
        .execute(&pool)
        .await
        .unwrap();

        let mut notice = notice(Event::Ticket, "");
        notice.actor = None;
        notice.ticket = Some((TicketEvent::Archived, 42));
        let client = Client::with_origin(
            api.uri().parse().unwrap(),
            torero::BotToken::parse("fixture").unwrap(),
        )
        .unwrap();
        notice.deliver(&pool, &directory, &client).await.unwrap();
        tokio::time::sleep(Duration::from_millis(100)).await;
        api.verify().await;
        let requests = api.received_requests().await.unwrap();
        assert!(
            requests
                .iter()
                .all(|r| r.url.path() != "/api/v1/channels/501/messages"),
            "the inactive route must stay silent"
        );
        let posted = requests
            .iter()
            .filter(|r| r.url.path() == "/api/v1/channels/500/messages")
            .count();
        assert_eq!(posted, 1, "exactly one delivery to the ticket route");
        let body = String::from_utf8_lossy(
            &requests
                .iter()
                .find(|r| r.url.path() == "/api/v1/channels/500/messages")
                .unwrap()
                .body,
        )
        .into_owned();
        assert!(body.contains("#42"), "{body}");
        assert!(
            body.contains("Quesadilla"),
            "automatic actor renders as the bot: {body}"
        );
        for forbidden in ["secret-subject", "internal note", "close reason text"] {
            assert!(!body.contains(forbidden), "{body}");
        }
    }
}
