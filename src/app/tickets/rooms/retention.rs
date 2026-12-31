//! Unattended retention sweep: one periodic worker for the whole bot, never
//! a sleeping task per ticket. Every due row is leased, re-validated against
//! the approved policy, owner and exact channel rules, then advanced through
//! archive, export and deletion phases with conditional writes only. Any
//! uncertain write outcome is left locked for manual verification instead of
//! being retried.

use std::time::Duration;

use sqlx::AnyPool;
use torero::ids::{MatadorId, ServerId};

use super::super::Desk;
use super::archive;
use super::store::{Expiry, Room, Rooms};
use super::transcript::{
    DeleteOrigin, DeleteOutcome, ExportJob, ExportOutcome, destination_verified,
};
use crate::app::logbook::TicketEvent;
use crate::app::session::{self, Scope};
use crate::config::ServerSettings;

struct DueTicket {
    scope: Scope,
    id: String,
    cutoff: i64,
}

/// One sweep worker per desk. Ticks are skipped rather than coalesced so a
/// slow round never queues overlapping work; when the desk is dropped the
/// worker terminates instead of holding the pool.
pub(in crate::app) fn start(desk: std::sync::Weak<Desk>) {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(30));
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tick.tick().await;
            let Some(desk) = desk.upgrade() else { break };
            if desk.sweep_due(session::now()).await.is_err() {
                tracing::warn!("ticket retention sweep unavailable");
            }
        }
    });
}

#[derive(PartialEq)]
pub(super) enum Evidence {
    /// All proofs hold; carries the current template revision the scheduled
    /// compare-and-swaps must guard against.
    Valid(i64),
    /// Confirmed owner or policy mismatch: cancel the schedule.
    Mismatch,
    /// Missing snapshot or channel evidence: defer, never destroy.
    Transient,
}

/// Full re-validation of the approved schedule. Cosmetic template edits do
/// not invalidate it: only the frozen room configuration, compared as a
/// whole including the approval, decides. The owner must still own the
/// server, transcripts must stay enabled with a distinct archive category,
/// the recorded staff role must be the configured one and still exist, the
/// duration must be one of the offered values, the bot panel must be
/// recorded and the source channel must still carry the exact lifecycle
/// overwrites for its state.
pub(super) async fn evidence_kind(
    settings: &ServerSettings,
    pool: &AnyPool,
    scope: &Scope,
    room: &Room,
) -> Evidence {
    let Some(retention) = &room.config.retention else {
        return Evidence::Mismatch;
    };
    if !matches!(retention.hours, 1 | 24 | 168) {
        return Evidence::Mismatch;
    }
    if room.staff_role != room.config.staff.as_str() {
        return Evidence::Mismatch;
    }
    if settings.admins.directory.bot_id().is_none() {
        return Evidence::Transient;
    }
    let Some(server) = settings.admins.directory.server(&scope.server) else {
        return Evidence::Transient;
    };
    let Some(owner) = server.owner_id() else {
        return Evidence::Transient;
    };
    if owner != &retention.owner {
        return Evidence::Mismatch;
    }
    if !room.config.transcript {
        return Evidence::Mismatch;
    }
    let Some(archive_category) = &room.config.archive_category else {
        return Evidence::Mismatch;
    };
    if *archive_category == room.config.category {
        return Evidence::Mismatch;
    }
    let Ok(staff_role) = MatadorId::parse(&room.staff_role) else {
        return Evidence::Mismatch;
    };
    if server.role_name(&staff_role).is_none() {
        return Evidence::Mismatch;
    }
    if room
        .panel
        .as_deref()
        .and_then(|raw| raw.parse::<u64>().ok())
        .is_none()
    {
        return Evidence::Mismatch;
    }
    // Only the room configuration decides; cosmetic edits to the ticket
    // panel text or topics never touch an approved schedule.
    let template = super::super::Tickets(pool.clone()).template(scope).await;
    let Ok(template) = template else {
        return Evidence::Transient;
    };
    if template.rooms.as_ref() != Some(&room.config) {
        return Evidence::Mismatch;
    }
    let Some(source) = room
        .channel
        .as_deref()
        .and_then(|raw| MatadorId::parse(raw).ok())
    else {
        return Evidence::Mismatch;
    };
    if !destination_verified(settings, pool, scope, room, &source, false).await {
        // A channel missing from the snapshot is transient; drifted rules
        // are evidence the schedule cannot act on either way.
        return Evidence::Transient;
    }
    Evidence::Valid(template.revision)
}

impl Desk {
    /// One bounded round of due retention work, oldest deadlines first.
    /// Items run sequentially under a hard per-item timeout; a slow or
    /// unreachable server never starves the others because the lease, not the
    /// worker, owns the row.
    // Keep the cursor and item budget together so skipped rows cannot consume the batch.
    pub(in crate::app) async fn sweep_due(&self, now: i64) -> sqlx::Result<()> {
        let rooms = Rooms(self.tickets.0.clone());
        if self.settings.admins.directory.bot_id().is_none() {
            return Ok(());
        }
        // Rows for other shards or servers must not occupy all eight slots.
        let mut after = (i64::MIN, String::new(), String::new());
        let mut processed = 0;
        loop {
            let page = rooms.due(now, &after).await?;
            let full = page.len() == 8;
            for (next, server, ticket, channel) in page {
                after = (next, server.clone(), ticket.clone());
                let Some(scope) = self.sweep_scope(&server, &channel).await else {
                    continue;
                };
                self.sweep_one(DueTicket {
                    scope,
                    id: ticket,
                    cutoff: now,
                })
                .await;
                processed += 1;
                if processed == 8 {
                    return Ok(());
                }
            }
            if !full {
                break;
            }
        }
        Ok(())
    }

    async fn sweep_one(&self, ticket: DueTicket) {
        let result = tokio::time::timeout(Duration::from_secs(90), self.sweep_inner(&ticket)).await;
        match result {
            Ok(Ok(())) => {}
            Ok(Err(error)) => {
                tracing::warn!(ticket = %ticket.id, %error, "retention work item failed")
            }
            Err(_) => tracing::warn!(ticket = %ticket.id, "retention work item timed out"),
        }
    }

    async fn sweep_scope(&self, server: &str, channel: &str) -> Option<Scope> {
        let server = ServerId::parse(server).ok()?;
        let admins = &self.settings.admins;
        if !admins.serves(&server) || admins.directory.server(&server)?.owner_id().is_none() {
            return None;
        }
        let scope = Scope {
            server,
            person: admins.directory.bot_id()?,
            channel: MatadorId::parse(channel).ok()?,
            admin: false,
        };
        scope
            .activated(&self.settings, &self.tickets.0)
            .await
            .then_some(scope)
    }

    async fn sweep_inner(&self, ticket: &DueTicket) -> sqlx::Result<()> {
        let scope = &ticket.scope;
        let rooms = Rooms(self.tickets.0.clone());
        let Some(room) = rooms.find(scope, &ticket.id).await? else {
            return Ok(());
        };
        if !rooms.lease(scope, &room, ticket.cutoff).await? {
            return Ok(());
        }
        let lang = self.settings.languages.lookup(Some(&scope.server)).await;
        lang.scope(self.sweep_phases(&rooms, ticket)).await
    }

    async fn sweep_phases(&self, rooms: &Rooms, ticket: &DueTicket) -> sqlx::Result<()> {
        for _ in 0..3 {
            let Some(room) = rooms.find(&ticket.scope, &ticket.id).await? else {
                break;
            };
            if room.pending.is_some() || room.delete_after.is_none() || room.cleanup_next.is_none()
            {
                break;
            }
            if !self.sweep_phase(rooms, &ticket.scope, &room).await? {
                break;
            }
        }
        Ok(())
    }

    async fn sweep_phase(&self, rooms: &Rooms, scope: &Scope, room: &Room) -> sqlx::Result<bool> {
        let revision = match evidence_kind(&self.settings, &self.tickets.0, scope, room).await {
            Evidence::Valid(revision) => revision,
            Evidence::Transient => return Ok(false),
            Evidence::Mismatch => {
                rooms.disarm(scope, room).await?;
                tracing::warn!(ticket = %room.id, "retention schedule cancelled: policy or owner changed");
                return Ok(false);
            }
        };
        match room.state.as_str() {
            "closed" => self.retention_archive(scope, room, revision).await,
            "archived" if room.exported.is_none() => self.retention_export(scope, room).await,
            "archived" => self.retention_delete(scope, room).await,
            _ => Ok(false),
        }
    }

    /// Timed archive: reserve under the current policy revision, move every
    /// participant overwrite to the archived rule, finish while keeping the
    /// schedule, then create the archive entry. A failed overwrite is never
    /// retried unattended: pending='archive' stays for manual verification.
    async fn retention_archive(
        &self,
        scope: &Scope,
        room: &Room,
        template_revision: i64,
    ) -> sqlx::Result<bool> {
        let rooms = Rooms(self.tickets.0.clone());
        let Some(reserved) = rooms
            .pend_scheduled_archive(
                scope.server.as_str(),
                &room.id,
                room.revision,
                template_revision,
                session::now(),
            )
            .await?
        else {
            return Ok(false);
        };
        let Some(channel) = room
            .channel
            .as_deref()
            .and_then(|raw| MatadorId::parse(raw).ok())
        else {
            return Ok(false);
        };
        let mut participants = vec![room.requester.clone()];
        participants.extend(rooms.guests(scope, room).await?);
        let mut confirmed = true;
        for person in participants {
            let Some(rule) = super::delivery::member_rule(&person, "archived") else {
                confirmed = false;
                break;
            };
            if self
                .client
                .channel(&channel)
                .set_overwrite(&rule)
                .await
                .is_err()
            {
                confirmed = false;
                break;
            }
        }
        if !confirmed {
            return Ok(false);
        }
        if !rooms
            .finish(scope, room, "archive", "archived", reserved, Expiry::Keep)
            .await?
        {
            return Ok(false);
        }
        self.settings
            .logbook
            .ticket(&scope.server, None, room.number, TicketEvent::Archived);
        if let Ok(Some(archived)) = rooms.find(scope, &room.id).await {
            archive::archive_entry(
                self.tickets.0.clone(),
                self.settings.clone(),
                self.client.clone(),
                scope,
                &archived,
            )
            .await;
        }
        Ok(true)
    }

    /// Timed export: same owned task, semaphore and timeout as the
    /// interactive export, entered only when the distinct archive entry is
    /// persisted and both channels verify. An archived row that restarted
    /// before its entry was created gets exactly one unattended creation
    /// here, never when the attempt marker is already 'pending'. A completed
    /// refusal from unreadable history disarms the schedule; a transient
    /// read failure leaves it ready for another lease. Ambiguous outcomes keep
    /// pending='export' and stop the pipeline.
    async fn retention_export(&self, scope: &Scope, room: &Room) -> sqlx::Result<bool> {
        let rooms = Rooms(self.tickets.0.clone());
        if room.config.archive_category.is_none() {
            return Ok(false);
        }
        if room.archive_channel.is_none() {
            // Restarted between the confirmed archive and the entry creation:
            // exactly one unattended attempt, never a retry of 'pending'.
            archive::archive_entry(
                self.tickets.0.clone(),
                self.settings.clone(),
                self.client.clone(),
                scope,
                room,
            )
            .await;
            return Ok(false);
        }
        let Some(destination) = room
            .archive_channel
            .as_deref()
            .filter(|raw| raw.chars().all(|c| c.is_ascii_digit()))
            .and_then(|raw| MatadorId::parse(raw).ok())
        else {
            return Ok(false);
        };
        if Some(destination.as_str()) == room.channel.as_deref() {
            return Ok(false);
        }
        if !destination_verified(
            &self.settings,
            &self.tickets.0,
            scope,
            room,
            &destination,
            true,
        )
        .await
        {
            return Ok(false);
        }
        let Ok(permit) = std::sync::Arc::clone(&self.export_permits).try_acquire_owned() else {
            return Ok(false);
        };
        let Some(reserved) = rooms
            .export_reserve(scope, room, destination.as_str())
            .await?
        else {
            return Ok(false);
        };
        let job = ExportJob {
            pool: self.tickets.0.clone(),
            client: self.client.clone(),
            settings: self.settings.clone(),
            scope: scope.clone(),
            room: room.clone(),
            destination,
            entry: true,
            reserved,
        };
        let outcome =
            tokio::time::timeout(Duration::from_secs(60), super::transcript::export_run(job)).await;
        drop(permit);
        if matches!(outcome, Ok(ExportOutcome::Refused))
            && let Some(current) = rooms.find(scope, &room.id).await?
            && current.revision == reserved + 1
            && current.exported.is_none()
        {
            rooms.disarm(scope, &current).await?;
            tracing::warn!(ticket = %room.id, "retention schedule cancelled: transcript cannot be exported");
        }
        Ok(matches!(outcome, Ok(ExportOutcome::Exported)))
    }

    /// Timed deletion: the shared verified core re-checks the receipt, the
    /// complete history, the owner, the policy and both channels' rules, then
    /// reserves under the current template revision. Confirmed evidence
    /// failures disarm the schedule; ambiguous deletions stay locked.
    async fn retention_delete(&self, scope: &Scope, room: &Room) -> sqlx::Result<bool> {
        let rooms = Rooms(self.tickets.0.clone());
        let outcome = self
            .delete_verified(scope, room, DeleteOrigin::Scheduled)
            .await?;
        match outcome {
            DeleteOutcome::Deleted
            | DeleteOutcome::RaceLost
            | DeleteOutcome::Deferred
            | DeleteOutcome::NoBot => Ok(false),
            DeleteOutcome::Ambiguous | DeleteOutcome::FinishLost => {
                tracing::warn!(ticket = %room.id, "scheduled deletion outcome uncertain: manual verification required");
                Ok(false)
            }
            _ => {
                rooms.disarm(scope, room).await?;
                tracing::warn!(ticket = %room.id, "retention schedule cancelled: deletion evidence no longer verifies");
                Ok(false)
            }
        }
    }
}

// Deterministic sweep tests: synthetic loopback fixtures only, never a live API.
#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use futures_util::{SinkExt, StreamExt};
    use serde_json::json;
    use sqlx::Row as _;
    use tokio::net::TcpListener;
    use tokio_tungstenite::accept_async;
    use tokio_tungstenite::tungstenite::Message as WsMessage;
    use torero::ids::MatadorId;
    use torero::{BotToken, Client, Gateway};
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;
    use crate::app::tickets::rooms::transcript::render_transcript;
    use crate::app::tickets::rooms::{Retention, RoomConfig, RoomJobs};
    use crate::app::tickets::template::Template;
    use crate::config::{AppConfig, EnvironmentValues};

    fn app_config(origin: Option<&str>) -> AppConfig {
        config_for(origin, "10:20")
    }

    fn config_for(origin: Option<&str>, admins: &str) -> AppConfig {
        AppConfig::parse(EnvironmentValues {
            token: Some("fixture"),
            config_admins: Some(admins),
            home_picture: Some("home-art"),
            base_url: origin,
            ..Default::default()
        })
        .unwrap()
    }

    fn ready(owner: &str) -> String {
        format!(
            r#"{{"t":"READY","d":{{"me":{{"id":"77"}},"servers":[{{"id":"10","name":"Fixture","owner_id":"{owner}",
"channels":[
{{"id":"50","server_id":"10","name":"Tickets","kind":"category"}},
{{"id":"51","server_id":"10","name":"Archive","kind":"category"}},
{{"id":"900","server_id":"10","name":"ticket-0007","kind":"text","parent_id":"50","overwrites":[
{{"target":"10","member":false,"allow":"0","deny":"1024"}},
{{"target":"42","member":true,"allow":"0","deny":"3072"}},
{{"target":"60","member":false,"allow":"68608","deny":"0"}},
{{"target":"77","member":true,"allow":"68608","deny":"0"}}]}},
{{"id":"910","server_id":"10","name":"closed-0007","kind":"text","parent_id":"51","overwrites":[
{{"target":"10","member":false,"allow":"0","deny":"1024"}},
{{"target":"60","member":false,"allow":"68608","deny":"0"}},
{{"target":"77","member":true,"allow":"68608","deny":"0"}}]}}],
"roles":[
{{"id":"10","server_id":"10","name":"everyone","permissions":"1024"}},
{{"id":"60","server_id":"10","name":"Support","permissions":"0"}},
{{"id":"62","server_id":"10","name":"Bot","permissions":"12"}}],
"members":[{{"user":{{"id":"77","bot":true}},"server_id":"10","roles":["62"]}}]}}]}}}}"#
        )
    }

    async fn feed(
        directory: torero::ServerCache,
        ready: &str,
    ) -> tokio::sync::mpsc::Sender<String> {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let gateway =
            Gateway::with_origin(url.parse().unwrap(), BotToken::parse("fixture").unwrap())
                .unwrap()
                .with_server_cache(directory.clone());
        tokio::spawn(async move {
            let _ = gateway.listen(|_| async {}).await;
        });
        let ready = ready.to_owned();
        let (tx, mut rx) = tokio::sync::mpsc::channel::<String>(4);
        tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let mut socket = accept_async(stream).await.unwrap();
            socket.send(WsMessage::text(ready)).await.unwrap();
            loop {
                tokio::select! {
                    update = rx.recv() => match update {
                        Some(update) => socket.send(WsMessage::text(update)).await.unwrap(),
                        None => break,
                    },
                    message = socket.next() => if message.is_none() { break },
                }
            }
        });
        wait_for(|| directory.status() == torero::CacheStatus::Ready).await;
        tx
    }

    async fn wait_for(mut condition: impl FnMut() -> bool) {
        tokio::time::timeout(Duration::from_secs(5), async {
            while !condition() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
    }

    fn config_with_retention(hours: i64) -> RoomConfig {
        RoomConfig {
            category: MatadorId::parse("50").unwrap(),
            staff: MatadorId::parse("60").unwrap(),
            prefix: "ticket".into(),
            archive_category: Some(MatadorId::parse("51").unwrap()),
            transcript: true,
            retention: Some(Retention {
                owner: MatadorId::parse("20").unwrap(),
                approval: MatadorId::parse("999").unwrap(),
                hours,
            }),
        }
    }

    fn desk(settings: &Arc<ServerSettings>, pool: sqlx::AnyPool, client: Client) -> Desk {
        Desk {
            alerts: crate::app::tickets::alerts::Alerts::start(
                pool.clone(),
                settings.clone(),
                client.clone(),
            ),
            room_jobs: RoomJobs::start(pool.clone(), settings.clone(), client.clone()),
            export_permits: std::sync::Arc::new(tokio::sync::Semaphore::new(4)),
            settings: settings.clone(),
            tickets: crate::app::tickets::store::Tickets(pool.clone()),
            pending: crate::app::session::Pending::new(),
            client,
        }
    }

    /// Seed an archived, exported, due ticket row plus the matching template.
    /// Returns the pool and the exact transcript text the live history renders.
    async fn seed(
        pool: &sqlx::AnyPool,
        config: &RoomConfig,
        template_rooms: Option<RoomConfig>,
        transcript: &str,
    ) {
        let template = Template {
            rooms: Some(template_rooms.unwrap_or_else(|| config.clone())),
            ..Template::default()
        };
        sqlx::query("INSERT INTO support_desks(server_id,revision,template) VALUES ('10',1,$1)")
            .bind(serde_json::to_string(&template).unwrap())
            .execute(pool)
            .await
            .unwrap();
        let mut frozen = serde_json::to_value(config).unwrap();
        frozen["template_revision"] = serde_json::Value::from(1);
        let now = session::now();
        let due = now - 5;
        sqlx::query(
            "INSERT INTO ticket_channels(server_id,ticket_id,requester,case_number,subject,body,topic,settings,staff_role,channel_id,panel_id,state,revision,updated_at,archive_channel,transcript,exported,export_destination,delete_after,cleanup_next,reason) VALUES ('10','t1','42',7,'Subject','Body','',$1,'60','900','901','archived',1,$2,'910',$3,'911','910',$4,$4,'done')",
        )
        .bind(serde_json::to_string(&frozen).unwrap())
        .bind(now)
        .bind(transcript)
        .bind(due)
        .execute(pool)
        .await
        .unwrap();
    }

    fn transcript_text(config: &RoomConfig) -> String {
        let now = session::now();
        let room = Room {
            id: "t1".into(),
            requester: "42".into(),
            number: 7,
            subject: "Subject".into(),
            body: "Body".into(),
            topic: String::new(),
            config: config.clone(),
            template_revision: 1,
            staff_role: "60".into(),
            channel: Some("900".into()),
            panel: Some("901".into()),
            assigned: None,
            state: "archived".into(),
            pending: None,
            reason: Some("done".into()),
            revision: 1,
            updated: now,
            priority: 0,
            archive_channel: Some("910".into()),
            exported: Some("911".into()),
            export_destination: Some("910".into()),
            delete_after: Some(now - 5),
            cleanup_next: Some(now - 5),
            delete_rate_limits: 0,
        };
        let lines = vec![(950u64, "42".to_string(), "hello".to_string())];
        render_transcript(&room, &lines).expect("transcript renders")
    }

    async fn mount_evidence(api: &MockServer) {
        Mock::given(method("GET"))
            .and(path("/api/v1/channels/910/messages"))
            .respond_with(ResponseTemplate::new(200).set_body_json(
                json!([{"id":"911","channel_id":"910","content":"transcript","author":{"id":"77"}}]),
            ))
            .mount(api)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/v1/channels/900/messages"))
            .and(wiremock::matchers::query_param_is_missing("before"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([
                {"id":"950","channel_id":"900","content":"hello","author":{"id":"42"}},
                {"id":"901","channel_id":"900","author":{"id":"77"}}
            ])))
            .mount(api)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/v1/channels/900/messages"))
            .and(wiremock::matchers::query_param("before", "901"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
            .mount(api)
            .await;
    }

    async fn schedule_row(pool: &sqlx::AnyPool) -> (String, Option<i64>, Option<String>) {
        let row = sqlx::query(
            "SELECT state,delete_after,pending FROM ticket_channels WHERE server_id='10' AND ticket_id='t1'",
        )
        .fetch_one(pool)
        .await
        .unwrap();
        (
            row.get::<String, _>("state"),
            row.get::<Option<i64>, _>("delete_after"),
            row.get::<Option<String>, _>("pending"),
        )
    }

    async fn harness(
        owner: &str,
    ) -> (
        Desk,
        sqlx::AnyPool,
        MockServer,
        tokio::sync::mpsc::Sender<String>,
    ) {
        let api = MockServer::start().await;
        let app = app_config(Some(&api.uri()));
        let settings = Arc::new(app_config(None).servers.unwrap());
        let directory = settings.admins.directory.clone();
        let updates = feed(directory, &ready(owner)).await;
        let store = crate::app::greetings::store::Store::open("sqlite::memory:")
            .await
            .unwrap();
        let pool = store.pool();
        let client = Client::with_origin(app.base_url, app.token).unwrap();
        let desk = desk(&settings, pool.clone(), client);
        (desk, pool, api, updates)
    }

    fn no_deletes(requests: &[wiremock::Request]) -> bool {
        requests
            .iter()
            .all(|r| !(r.method.as_str() == "DELETE" && r.url.path() == "/api/v1/channels/900"))
    }

    #[tokio::test]
    async fn inactive_public_server_does_not_starve_an_activated_server() {
        let api = MockServer::start().await;
        let app = config_for(Some(&api.uri()), "public,10:20");
        let settings = Arc::new(app.servers.unwrap());
        let mut snapshot: serde_json::Value = serde_json::from_str(&ready("20")).unwrap();
        snapshot["d"]["servers"]
            .as_array_mut()
            .unwrap()
            .push(json!({"id":"11","owner_id":"21"}));
        let directory = settings.admins.directory.clone();
        let _updates = feed(directory.clone(), &snapshot.to_string()).await;
        assert!(directory.server(&ServerId::parse("11").unwrap()).is_some());
        let store = crate::app::greetings::store::Store::open("sqlite::memory:")
            .await
            .unwrap();
        let pool = store.pool();
        let desk = desk(
            &settings,
            pool.clone(),
            Client::with_origin(app.base_url, app.token).unwrap(),
        );
        let config = config_with_retention(1);
        seed(&pool, &config, None, &transcript_text(&config)).await;
        for id in 1..=8 {
            sqlx::query(
                "INSERT INTO ticket_channels(server_id,ticket_id,requester,case_number,subject,body,topic,settings,staff_role,channel_id,panel_id,state,revision,updated_at,delete_after,cleanup_next)
                 SELECT '11',$1,requester,$2,subject,body,topic,settings,staff_role,$3,panel_id,state,revision,updated_at,delete_after-1,cleanup_next-1
                 FROM ticket_channels WHERE server_id='10'",
            )
            .bind(id.to_string())
            .bind(id)
            .bind((1000 + id).to_string())
            .execute(&pool)
            .await
            .unwrap();
        }
        mount_evidence(&api).await;
        Mock::given(method("DELETE"))
            .and(path("/api/v1/channels/900"))
            .respond_with(ResponseTemplate::new(204))
            .mount(&api)
            .await;
        desk.sweep_due(session::now()).await.unwrap();
        assert_eq!(schedule_row(&pool).await, ("removed".into(), None, None));
    }

    #[tokio::test]
    async fn sweep_deletes_exactly_once_when_evidence_holds() {
        let (desk, pool, api, _updates) = harness("20").await;
        let config = config_with_retention(1);
        seed(&pool, &config, None, &transcript_text(&config)).await;
        mount_evidence(&api).await;
        Mock::given(method("DELETE"))
            .and(path("/api/v1/channels/900"))
            .respond_with(ResponseTemplate::new(204))
            .expect(1)
            .mount(&api)
            .await;
        desk.sweep_due(session::now()).await.unwrap();
        let (state, delete_after, _) = schedule_row(&pool).await;
        assert_eq!(
            state, "removed",
            "confirmed deletion marks the room removed"
        );
        assert_eq!(
            delete_after, None,
            "the schedule must be cleared after deletion"
        );
        // A duplicate sweep (crash/restart window) finds nothing due and never repeats the delete.
        desk.sweep_due(session::now()).await.unwrap();
        tokio::time::sleep(Duration::from_millis(100)).await;
        api.verify().await;
    }

    #[tokio::test]
    async fn overdue_closed_ticket_restarts_archives_exports_and_deletes() {
        use crate::app::greetings::store::Store;

        let api = MockServer::start().await;
        let file = std::env::temp_dir().join(format!(
            "quesadilla-retention-{}-{}.sqlite3",
            std::process::id(),
            api.address().port()
        ));
        assert!(!file.exists());
        let url = format!("sqlite://{}?mode=rwc", file.display());
        let config = config_with_retention(1);
        let store = Store::open(&url).await.unwrap();
        let pool = store.pool();
        seed(&pool, &config, None, &transcript_text(&config)).await;
        sqlx::query("UPDATE ticket_channels SET state='closed',archive_channel=NULL,transcript=NULL,exported=NULL,export_destination=NULL")
            .execute(&pool)
            .await
            .unwrap();
        pool.close().await;
        drop(store);

        let app = app_config(Some(&api.uri()));
        let settings = Arc::new(app_config(None).servers.unwrap());
        let directory = settings.admins.directory.clone();
        let mut initial: serde_json::Value = serde_json::from_str(&ready("20")).unwrap();
        let channels = initial["d"]["servers"][0]["channels"]
            .as_array_mut()
            .unwrap();
        channels.pop().unwrap();
        channels[2]["overwrites"][1]["allow"] = json!("66560");
        channels[2]["overwrites"][1]["deny"] = json!("2048");
        let updates = feed(directory.clone(), &initial.to_string()).await;
        let store = Store::open(&url).await.unwrap();
        let pool = store.pool();
        let desk = Arc::new(desk(
            &settings,
            pool.clone(),
            Client::with_origin(app.base_url, app.token).unwrap(),
        ));
        let now = session::now();
        let (state, due, pending) = schedule_row(&pool).await;
        assert_eq!(state, "closed");
        assert!(due.unwrap() < now);
        assert_eq!(pending, None);

        let fresh: serde_json::Value = serde_json::from_str(&ready("20")).unwrap();
        let server = &fresh["d"]["servers"][0];
        Mock::given(method("PUT"))
            .and(path("/api/v1/channels/900/overwrites/42"))
            .respond_with(ResponseTemplate::new(204))
            .expect(1)
            .mount(&api)
            .await;
        Mock::given(method("POST"))
            .and(path("/api/v1/servers/10/channels"))
            .respond_with(ResponseTemplate::new(201).set_body_json(&server["channels"][3]))
            .expect(1)
            .mount(&api)
            .await;
        Mock::given(method("POST"))
            .and(path("/api/v1/channels/910/messages"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(json!({"id":"911","channel_id":"910"})),
            )
            .expect(2)
            .mount(&api)
            .await;
        Mock::given(method("POST"))
            .and(path("/api/v1/channels/910/files"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"id":"920"})))
            .expect(1)
            .mount(&api)
            .await;
        Mock::given(method("DELETE"))
            .and(path("/api/v1/channels/900"))
            .respond_with(ResponseTemplate::new(204))
            .expect(1)
            .mount(&api)
            .await;
        mount_evidence(&api).await;

        start(Arc::downgrade(&desk));
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                let entry: Option<String> = sqlx::query_scalar(
                    "SELECT archive_channel FROM ticket_channels WHERE server_id='10'",
                )
                .fetch_one(&pool)
                .await
                .unwrap();
                if entry.as_deref() == Some("910") {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
        wait_for(|| Arc::strong_count(&desk) == 1).await;
        assert_eq!(schedule_row(&pool).await, ("archived".into(), due, None));
        assert!(no_deletes(&api.received_requests().await.unwrap()));
        updates
            .send(json!({"t":"SERVER_UPDATE","d":server}).to_string())
            .await
            .unwrap();
        wait_for(|| {
            directory
                .server(&ServerId::parse("10").unwrap())
                .is_some_and(|snapshot| {
                    snapshot
                        .channel_description(&MatadorId::parse("910").unwrap())
                        .is_some()
                })
        })
        .await;
        let lease_end: i64 = sqlx::query_scalar("SELECT cleanup_next FROM ticket_channels")
            .fetch_one(&pool)
            .await
            .unwrap();
        desk.sweep_due(lease_end).await.unwrap();
        assert_eq!(schedule_row(&pool).await, ("removed".into(), None, None));
        api.verify().await;
        pool.close().await;
        std::fs::remove_file(file).unwrap();
    }

    #[tokio::test]
    async fn sweep_skips_unserved_tickets_retries_read_then_accepts_delete_404() {
        let (desk, pool, api, _updates) = harness("20").await;
        let config = config_with_retention(1);
        seed(&pool, &config, None, &transcript_text(&config)).await;
        for server in 11..=18 {
            sqlx::query(
                "INSERT INTO ticket_channels(server_id,ticket_id,requester,case_number,subject,body,topic,settings,staff_role,channel_id,panel_id,state,revision,updated_at,delete_after,cleanup_next)
                 SELECT $1,ticket_id,requester,case_number,subject,body,topic,settings,staff_role,channel_id,panel_id,state,revision,updated_at,delete_after-1,cleanup_next-1
                 FROM ticket_channels WHERE server_id='10'",
            )
            .bind(server.to_string())
            .execute(&pool)
            .await
            .unwrap();
        }
        let unavailable = Mock::given(method("GET"))
            .and(path("/api/v1/channels/910/messages"))
            .respond_with(ResponseTemplate::new(503))
            .expect(1)
            .mount_as_scoped(&api)
            .await;
        desk.sweep_due(session::now()).await.unwrap();
        let (state, due, pending) = schedule_row(&pool).await;
        assert_eq!(state, "archived");
        assert!(due.is_some());
        assert_eq!(pending, None);
        assert!(no_deletes(&api.received_requests().await.unwrap()));
        drop(unavailable);
        mount_evidence(&api).await;
        let lease_end: i64 =
            sqlx::query_scalar("SELECT cleanup_next FROM ticket_channels WHERE server_id='10'")
                .fetch_one(&pool)
                .await
                .unwrap();
        let rate_limited = Mock::given(method("DELETE"))
            .and(path("/api/v1/channels/900"))
            .respond_with(ResponseTemplate::new(429).insert_header("Retry-After", "90"))
            .expect(1)
            .mount_as_scoped(&api)
            .await;
        desk.sweep_due(lease_end).await.unwrap();
        assert_eq!(schedule_row(&pool).await, ("archived".into(), due, None));
        drop(rate_limited);
        Mock::given(method("DELETE"))
            .and(path("/api/v1/channels/900"))
            .respond_with(ResponseTemplate::new(404))
            .expect(1)
            .mount(&api)
            .await;
        desk.sweep_due(lease_end + 120).await.unwrap();
        assert_eq!(schedule_row(&pool).await, ("removed".into(), None, None));
        api.verify().await;
    }

    #[tokio::test]
    async fn repeated_delete_rate_limits_exhaust_the_persisted_budget() {
        let (desk, pool, api, _updates) = harness("20").await;
        let config = config_with_retention(1);
        seed(&pool, &config, None, &transcript_text(&config)).await;
        mount_evidence(&api).await;
        Mock::given(method("DELETE"))
            .and(path("/api/v1/channels/900"))
            .respond_with(ResponseTemplate::new(429).insert_header("Retry-After", "90"))
            .expect(3)
            .mount(&api)
            .await;
        let mut now = session::now();
        for expected in 1..=3 {
            desk.sweep_due(now).await.unwrap();
            let (count, next) = delete_retry_state(&pool).await;
            assert_eq!(count, expected);
            assert_eq!(schedule_row(&pool).await.2, None);
            if let Some(next) = next {
                assert!(next > now);
                desk.sweep_due(next - 1).await.unwrap();
                assert_eq!(delete_retry_state(&pool).await, (count, Some(next)));
                now = next;
            }
        }
        desk.sweep_due(now + 120).await.unwrap();
        assert_eq!(delete_retry_state(&pool).await, (3, None));
        assert_eq!(schedule_row(&pool).await, ("archived".into(), None, None));
        api.verify().await;
    }

    async fn delete_retry_state(pool: &sqlx::AnyPool) -> (i64, Option<i64>) {
        sqlx::query_as(
            "SELECT delete_rate_limits,cleanup_next FROM ticket_channels WHERE server_id='10'",
        )
        .fetch_one(pool)
        .await
        .unwrap()
    }

    #[tokio::test]
    async fn sweep_stops_and_disarms_when_template_no_longer_matches() {
        let (desk, pool, api, _updates) = harness("20").await;
        let config = config_with_retention(1);
        let mut drifted = config.clone();
        drifted.prefix = "drifted".into();
        seed(&pool, &config, Some(drifted), &transcript_text(&config)).await;
        mount_evidence(&api).await;
        desk.sweep_due(session::now()).await.unwrap();
        let (state, delete_after, _) = schedule_row(&pool).await;
        assert_eq!(state, "archived", "policy drift must stop the deletion");
        assert_eq!(delete_after, None, "policy drift disarms the schedule");
        assert!(
            no_deletes(&api.received_requests().await.unwrap()),
            "no destructive call on policy drift"
        );
    }

    #[tokio::test]
    async fn sweep_stops_and_disarms_when_history_changed() {
        let (desk, pool, api, _updates) = harness("20").await;
        let config = config_with_retention(1);
        seed(&pool, &config, None, "corrupted").await;
        mount_evidence(&api).await;
        desk.sweep_due(session::now()).await.unwrap();
        let (state, delete_after, _) = schedule_row(&pool).await;
        assert_eq!(state, "archived", "changed history must stop the deletion");
        assert_eq!(delete_after, None, "changed history disarms the schedule");
        assert!(
            no_deletes(&api.received_requests().await.unwrap()),
            "no destructive call on changed history"
        );
    }

    #[tokio::test]
    async fn sweep_stops_and_disarms_when_owner_changed() {
        let (desk, pool, api, _updates) = harness("21").await;
        let config = config_with_retention(1);
        seed(&pool, &config, None, &transcript_text(&config)).await;
        mount_evidence(&api).await;
        desk.sweep_due(session::now()).await.unwrap();
        let (state, delete_after, _) = schedule_row(&pool).await;
        assert_eq!(state, "archived", "an owner change must stop the deletion");
        assert_eq!(delete_after, None, "owner mismatch disarms the schedule");
        assert!(
            no_deletes(&api.received_requests().await.unwrap()),
            "no destructive call on owner change"
        );
    }
}
