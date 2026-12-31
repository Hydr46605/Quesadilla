use sqlx::{AnyPool, Result};

use super::RoomConfig;
use crate::app::session::{self, Scope};

pub(super) const MAX_DELETE_RATE_LIMITS: i64 = 3;
const SWEEP_LEASE_SECONDS: i64 = 120;

#[derive(Clone)]
pub struct Room {
    pub id: String,
    pub requester: String,
    pub number: i64,
    pub subject: String,
    pub body: String,
    pub topic: String,
    pub config: RoomConfig,
    pub template_revision: i64,
    pub staff_role: String,
    pub channel: Option<String>,
    pub panel: Option<String>,
    pub assigned: Option<String>,
    pub state: String,
    pub pending: Option<String>,
    pub reason: Option<String>,
    pub revision: i64,
    pub updated: i64,
    pub priority: i64,
    pub archive_channel: Option<String>,
    pub exported: Option<String>,
    pub export_destination: Option<String>,
    pub delete_after: Option<i64>,
    pub cleanup_next: Option<i64>,
    pub delete_rate_limits: i64,
}

impl Room {
    pub fn open(&self) -> bool {
        self.state == "open"
    }
    pub fn named(&self) -> String {
        format!("{}-{:04}", self.config.prefix, self.number)
    }
}

/// Flat projection matching the SELECT aliases below. Column names are
/// centralized so every query reads the same shape.
#[derive(sqlx::FromRow)]
struct Row {
    id: String,
    requester: String,
    number: i64,
    subject: String,
    body: String,
    topic: String,
    settings: String,
    staff_role: String,
    channel: Option<String>,
    panel: Option<String>,
    assigned: Option<String>,
    state: String,
    pending: Option<String>,
    reason: Option<String>,
    revision: i64,
    updated: i64,
    priority: i64,
    archive_channel: Option<String>,
    exported: Option<String>,
    export_destination: Option<String>,
    delete_after: Option<i64>,
    cleanup_next: Option<i64>,
    delete_rate_limits: i64,
}

fn row(
    Row {
        id,
        requester,
        number,
        subject,
        body,
        topic,
        settings,
        staff_role,
        channel,
        panel,
        assigned,
        state,
        pending,
        reason,
        revision,
        updated,
        priority,
        archive_channel,
        exported,
        export_destination,
        delete_after,
        cleanup_next,
        delete_rate_limits,
    }: Row,
) -> Option<Room> {
    let parsed: serde_json::Value = serde_json::from_str(&settings).ok()?;
    let config: RoomConfig = serde_json::from_value(parsed.clone()).ok()?;
    let template_revision = parsed.get("template_revision")?.as_i64()?;
    Some(Room {
        id,
        requester,
        number,
        subject,
        body,
        topic,
        config,
        template_revision,
        staff_role,
        channel,
        panel,
        assigned,
        state,
        pending,
        reason,
        revision,
        updated,
        priority,
        archive_channel,
        exported,
        export_destination,
        delete_after,
        cleanup_next,
        delete_rate_limits,
    })
}

macro_rules! select {
    ($tail:literal) => {
        concat!("SELECT ticket_id AS id,requester,case_number AS number,subject,body,topic,settings,staff_role,channel_id AS channel,panel_id AS panel,assigned,state,pending,reason,revision,updated_at AS updated,priority,archive_channel,exported,export_destination,delete_after,cleanup_next,delete_rate_limits FROM ticket_channels ", $tail)
    };
}

pub struct Rooms(pub AnyPool);

/// What a confirmed transition does to the automatic-removal schedule.
/// `Arm` starts the clock at close, `Clear` cancels it (reopen or manual
/// archive), `Keep` preserves it for the timed archive step only.
#[derive(Clone, Copy, PartialEq)]
pub enum Expiry {
    Arm(i64),
    Clear,
    Keep,
}

/// The requester-supplied fields frozen into a new channel ticket.
pub struct Request<'a> {
    pub id: &'a str,
    pub subject: &'a str,
    pub body: &'a str,
    pub topic: &'a str,
}

/// One participant change committed with its lock release.
pub struct GuestChange<'a> {
    pub person: &'a str,
    pub author: &'a str,
    pub adding: bool,
}

impl Rooms {
    /// Reserve the case number and active slot in one transaction. The insert
    /// only succeeds while intake accepts and the template revision is current.
    /// The frozen settings carry the template revision so delivery can detect
    /// a template change before the channel write.
    pub async fn reserve(
        &self,
        scope: &Scope,
        request: &Request<'_>,
        config: &RoomConfig,
        revision: i64,
    ) -> Result<Option<i64>> {
        let mut frozen = serde_json::to_value(config)
            .map_err(|_| sqlx::Error::Protocol("invalid room config".into()))?;
        frozen["template_revision"] = serde_json::Value::from(revision);
        let settings = serde_json::to_string(&frozen)
            .map_err(|_| sqlx::Error::Protocol("invalid room config".into()))?;
        let mut tx = self.0.begin().await?;
        let number = sqlx::query_scalar::<_, i64>(
            "INSERT INTO ticket_counters(server_id,last_number) VALUES ($1,1)
             ON CONFLICT(server_id) DO UPDATE SET last_number=ticket_counters.last_number+1 RETURNING last_number",
        )
        .bind(scope.server.as_str())
        .fetch_one(&mut *tx)
        .await?;
        let inserted = sqlx::query(
            "INSERT INTO ticket_channels(server_id,ticket_id,requester,case_number,subject,body,topic,settings,staff_role,state,updated_at)
             SELECT $1,$2,$3,$4,$5,$6,$7,$8,$9,'creating',$10 WHERE NOT EXISTS
             (SELECT 1 FROM ticket_settings WHERE server_id=$1 AND accepting=0)
             AND COALESCE((SELECT revision FROM support_desks WHERE server_id=$1),0)=$11
             ON CONFLICT DO NOTHING",
        )
        .bind(scope.server.as_str())
        .bind(request.id)
        .bind(scope.person.as_str())
        .bind(number)
        .bind(request.subject)
        .bind(request.body)
        .bind(request.topic)
        .bind(settings)
        .bind(config.staff.as_str())
        .bind(session::now())
        .bind(revision)
        .execute(&mut *tx)
        .await?;
        if inserted.rows_affected() != 1 {
            return Ok(None);
        }
        tx.commit().await?;
        Ok(Some(number))
    }

    pub async fn confirm(&self, scope: &Scope, id: &str, channel: &str) -> Result<bool> {
        let changed = sqlx::query(
            "UPDATE ticket_channels SET channel_id=$1,state='open',updated_at=$2
             WHERE server_id=$3 AND ticket_id=$4 AND state IN ('creating','uncertain')",
        )
        .bind(channel)
        .bind(session::now())
        .bind(scope.server.as_str())
        .bind(id)
        .execute(&self.0)
        .await?;
        Ok(changed.rows_affected() == 1)
    }

    pub async fn uncertain(&self, scope: &Scope, id: &str) -> Result<()> {
        sqlx::query(
            "UPDATE ticket_channels SET state='uncertain',revision=revision+1,updated_at=$1
             WHERE server_id=$2 AND ticket_id=$3 AND state='creating'",
        )
        .bind(session::now())
        .bind(scope.server.as_str())
        .bind(id)
        .execute(&self.0)
        .await?;
        Ok(())
    }

    /// Drop a reservation whose creation job was never dispatched. Safe because
    /// no channel write was attempted: the slot is freed without recovery.
    pub async fn drop_reservation(&self, scope: &Scope, id: &str) -> Result<()> {
        sqlx::query(
            "UPDATE ticket_channels SET state='removed',revision=revision+1,updated_at=$1
             WHERE server_id=$2 AND ticket_id=$3 AND state='creating' AND channel_id IS NULL",
        )
        .bind(session::now())
        .bind(scope.server.as_str())
        .bind(id)
        .execute(&self.0)
        .await?;
        Ok(())
    }

    pub async fn set_panel(&self, scope: &Scope, id: &str, panel: &str) -> Result<()> {
        sqlx::query("UPDATE ticket_channels SET panel_id=$1 WHERE server_id=$2 AND ticket_id=$3")
            .bind(panel)
            .bind(scope.server.as_str())
            .bind(id)
            .execute(&self.0)
            .await?;
        Ok(())
    }

    pub async fn find(&self, scope: &Scope, id: &str) -> Result<Option<Room>> {
        let found = sqlx::query_as::<_, Row>(select!("WHERE server_id=$1 AND ticket_id=$2"))
            .bind(scope.server.as_str())
            .bind(id)
            .fetch_optional(&self.0)
            .await?;
        Ok(found.and_then(row))
    }

    pub async fn find_channel(&self, scope: &Scope, channel: &str) -> Result<Option<Room>> {
        let found = sqlx::query_as::<_, Row>(select!("WHERE server_id=$1 AND channel_id=$2"))
            .bind(scope.server.as_str())
            .bind(channel)
            .fetch_optional(&self.0)
            .await?;
        Ok(found.and_then(row))
    }

    pub async fn active(&self, scope: &Scope) -> Result<Option<Room>> {
        let found = sqlx::query_as::<_, Row>(select!(
            "WHERE server_id=$1 AND requester=$2 AND (state IN ('creating','open','uncertain') OR pending='reopen') ORDER BY updated_at DESC LIMIT 1"
        ))
        .bind(scope.server.as_str())
        .bind(scope.person.as_str())
        .fetch_optional(&self.0)
        .await?;
        Ok(found.and_then(row))
    }

    /// Staff roles in use by rows of one state, so the queue can intersect them
    /// with the viewer's fresh member roles in a single batch.
    pub async fn staff_roles_in_use(&self, scope: &Scope, state: &str) -> Result<Vec<String>> {
        sqlx::query_scalar::<_, String>(
            "SELECT DISTINCT staff_role FROM ticket_channels WHERE server_id=$1 AND state=$2",
        )
        .bind(scope.server.as_str())
        .bind(state)
        .fetch_all(&self.0)
        .await
    }

    pub async fn any_rows(&self, scope: &Scope) -> Result<bool> {
        let found = sqlx::query_scalar::<_, i64>(
            "SELECT CAST(1 AS BIGINT) FROM ticket_channels WHERE server_id=$1 AND state<>'removed' LIMIT 1",
        )
        .bind(scope.server.as_str())
        .fetch_optional(&self.0)
        .await?;
        Ok(found.is_some())
    }

    /// One queue page, scoped to the frozen staff roles the viewer actually
    /// holds. `None` means unscoped (administrators); an empty list no rows.
    pub async fn list(
        &self,
        scope: &Scope,
        state: &str,
        page: u32,
        roles: Option<&[String]>,
    ) -> Result<Vec<Room>> {
        let filter = match roles {
            None => String::new(),
            Some([]) => return Ok(Vec::new()),
            Some(roles) => {
                let marks = (0..roles.len())
                    .map(|i| format!("${}", i + 4))
                    .collect::<Vec<_>>()
                    .join(",");
                format!("AND staff_role IN ({marks})")
            }
        };
        // AssertSqlSafe: the only interpolation is the bind positions
        // themselves; role IDs are always bound, never concatenated.
        let sql = format!(
            "{} WHERE server_id=$1 AND state=$2 {filter} ORDER BY priority DESC,updated_at DESC,ticket_id DESC LIMIT 6 OFFSET $3",
            select!("")
        );
        let mut query = sqlx::query_as::<_, Row>(sqlx::AssertSqlSafe(sql))
            .bind(scope.server.as_str())
            .bind(state)
            .bind(i64::from(page) * 5);
        if let Some(roles) = roles {
            for role in roles {
                query = query.bind(role);
            }
        }
        let rows = query.fetch_all(&self.0).await?;
        Ok(rows.into_iter().filter_map(row).collect())
    }

    pub async fn stale(&self, scope: &Scope, grace: i64) -> Result<Vec<Room>> {
        let rows = sqlx::query_as::<_, Row>(select!(
            "WHERE server_id=$1 AND state IN ('creating','uncertain') AND updated_at<=$2 ORDER BY updated_at LIMIT 5"
        ))
        .bind(scope.server.as_str())
        .bind(session::now() - grace)
        .fetch_all(&self.0)
        .await?;
        Ok(rows.into_iter().filter_map(row).collect())
    }

    /// Compare-and-swap the persistent transition lock. The close reason is
    /// persisted here so an interrupted write and every retry keep it. Returns
    /// the freshly reserved revision, which the finish must match.
    pub async fn pend(
        &self,
        scope: &Scope,
        room: &Room,
        transition: &str,
        reason: Option<&str>,
    ) -> Result<Option<i64>> {
        let changed = sqlx::query_scalar::<_, i64>(
            "UPDATE ticket_channels SET pending=$1,reason=COALESCE($2,reason),revision=revision+1,updated_at=$3
             WHERE server_id=$4 AND ticket_id=$5 AND revision=$6 AND pending IS NULL
             AND ($1<>'reopen' OR (state='closed' AND (delete_after IS NULL OR delete_after>$3)))
             RETURNING revision",
        )
        .bind(transition)
        .bind(reason)
        .bind(session::now())
        .bind(scope.server.as_str())
        .bind(&room.id)
        .bind(room.revision)
        .fetch_optional(&self.0)
        .await;
        match changed {
            Err(sqlx::Error::Database(e)) if e.is_unique_violation() => Ok(None),
            Err(e) => Err(e),
            Ok(revision) => Ok(revision),
        }
    }

    /// Reserve one retry of an interrupted transition. Only rows still pending
    /// the same operation at the exact revision, untouched for the retry grace,
    /// can be retried; the timestamp and revision move forward together so a
    /// second retry cannot race the first write.
    pub async fn retry_reserve(
        &self,
        scope: &Scope,
        room: &Room,
        transition: &str,
        grace: i64,
    ) -> Result<Option<i64>> {
        let changed = sqlx::query_scalar::<_, i64>(
            "UPDATE ticket_channels SET revision=revision+1,updated_at=$1
             WHERE server_id=$2 AND ticket_id=$3 AND revision=$4 AND pending=$5 AND updated_at<=$6
             RETURNING revision",
        )
        .bind(session::now())
        .bind(scope.server.as_str())
        .bind(&room.id)
        .bind(room.revision)
        .bind(transition)
        .bind(session::now() - grace)
        .fetch_optional(&self.0)
        .await?;
        Ok(changed)
    }

    /// Complete a transition after the confirmed access change. Reopening
    /// clears the assignment and the close reason; archiving preserves them.
    /// The revision guard matches the exact reservation that ran the write.
    pub async fn finish(
        &self,
        scope: &Scope,
        room: &Room,
        transition: &str,
        state: &str,
        revision: i64,
        expiry: Expiry,
    ) -> Result<bool> {
        let now = session::now();
        let changed = sqlx::query(
            "UPDATE ticket_channels SET state=$1,pending=NULL,
             assigned=CASE WHEN $1='open' THEN NULL ELSE assigned END,
             reason=CASE WHEN $1='open' THEN NULL ELSE reason END,
             delete_after=CASE
                WHEN $7='arm' THEN $2+$8
                WHEN $7='keep' THEN delete_after
                ELSE NULL END,
             cleanup_next=CASE
                WHEN $7='arm' THEN $2+$8
                WHEN $7='keep' THEN cleanup_next
                ELSE NULL END,
             delete_rate_limits=CASE WHEN $7='keep' THEN delete_rate_limits ELSE 0 END,
             revision=revision+1,updated_at=$2
             WHERE server_id=$3 AND ticket_id=$4 AND pending=$5 AND revision=$6",
        )
        .bind(state)
        .bind(now)
        .bind(scope.server.as_str())
        .bind(&room.id)
        .bind(transition)
        .bind(revision)
        .bind(match expiry {
            Expiry::Arm(_) => "arm",
            Expiry::Keep => "keep",
            Expiry::Clear => "clear",
        })
        .bind(match expiry {
            Expiry::Arm(hours) => hours * 3600,
            _ => 0,
        })
        .execute(&self.0)
        .await?;
        Ok(changed.rows_affected() == 1)
    }

    /// Assignment changes need no channel permission update.
    pub async fn assign(&self, scope: &Scope, room: &Room, assignee: Option<&str>) -> Result<bool> {
        let changed = sqlx::query(
            "UPDATE ticket_channels SET assigned=$1,revision=revision+1,updated_at=$2
             WHERE server_id=$3 AND ticket_id=$4 AND revision=$5 AND state='open' AND pending IS NULL",
        )
        .bind(assignee)
        .bind(session::now())
        .bind(scope.server.as_str())
        .bind(&room.id)
        .bind(room.revision)
        .execute(&self.0)
        .await?;
        Ok(changed.rows_affected() == 1)
    }

    pub async fn set_priority(&self, scope: &Scope, room: &Room, priority: i64) -> Result<bool> {
        let changed = sqlx::query(
            "UPDATE ticket_channels SET priority=$1,revision=revision+1,updated_at=$2
             WHERE server_id=$3 AND ticket_id=$4 AND revision=$5 AND pending IS NULL",
        )
        .bind(priority)
        .bind(session::now())
        .bind(scope.server.as_str())
        .bind(&room.id)
        .bind(room.revision)
        .execute(&self.0)
        .await?;
        Ok(changed.rows_affected() == 1)
    }

    pub async fn guests(&self, scope: &Scope, room: &Room) -> Result<Vec<String>> {
        sqlx::query_scalar::<_, String>(
            "SELECT person FROM ticket_channel_guests WHERE server_id=$1 AND ticket_id=$2 ORDER BY created_at",
        )
        .bind(scope.server.as_str())
        .bind(&room.id)
        .fetch_all(&self.0)
        .await
    }

    pub async fn add_note(
        &self,
        scope: &Scope,
        room: &Room,
        note: &str,
        author: &str,
        body: &str,
    ) -> Result<()> {
        sqlx::query(
            "INSERT INTO ticket_channel_notes(server_id,ticket_id,note_id,author,body,created_at) VALUES ($1,$2,$3,$4,$5,$6)",
        )
        .bind(scope.server.as_str())
        .bind(&room.id)
        .bind(note)
        .bind(author)
        .bind(body)
        .bind(session::now())
        .execute(&self.0)
        .await?;
        Ok(())
    }

    pub async fn notes(
        &self,
        scope: &Scope,
        room: &Room,
        page: u32,
    ) -> Result<Vec<(String, String, i64)>> {
        sqlx::query_as::<_, (String, String, i64)>(
            "SELECT author,body,created_at FROM ticket_channel_notes WHERE server_id=$1 AND ticket_id=$2 ORDER BY created_at DESC,note_id DESC LIMIT 6 OFFSET $3",
        )
        .bind(scope.server.as_str())
        .bind(&room.id)
        .bind(i64::from(page) * 5)
        .fetch_all(&self.0)
        .await
    }

    /// Mark the archive-entry attempt before any create, so a crash or an
    /// ambiguous outcome is never retried blindly. 'pending' cannot collide
    /// with a real channel id because Matador ids are numeric.
    pub async fn archive_attempt(&self, scope: &Scope, room: &Room) -> Result<bool> {
        let changed = sqlx::query(
            "UPDATE ticket_channels SET archive_channel='pending'
             WHERE server_id=$1 AND ticket_id=$2 AND revision=$3 AND state='archived' AND archive_channel IS NULL",
        )
        .bind(scope.server.as_str())
        .bind(&room.id)
        .bind(room.revision)
        .execute(&self.0)
        .await?;
        Ok(changed.rows_affected() == 1)
    }

    pub async fn archive_created(&self, scope: &Scope, room: &Room, channel: &str) -> Result<bool> {
        let changed = sqlx::query(
            "UPDATE ticket_channels SET archive_channel=$1
             WHERE server_id=$2 AND ticket_id=$3 AND revision=$4 AND archive_channel='pending'",
        )
        .bind(channel)
        .bind(scope.server.as_str())
        .bind(&room.id)
        .bind(room.revision)
        .execute(&self.0)
        .await?;
        Ok(changed.rows_affected() == 1)
    }

    /// The stored transcript text, loaded only for the deletion comparison:
    /// the megabyte-scale column stays out of every ordinary queue, panel
    /// and control query.
    pub async fn transcript_text(&self, scope: &Scope, room: &Room) -> Result<Option<String>> {
        sqlx::query_scalar::<_, Option<String>>(
            "SELECT transcript FROM ticket_channels WHERE server_id=$1 AND ticket_id=$2 AND revision=$3",
        )
        .bind(scope.server.as_str())
        .bind(&room.id)
        .bind(room.revision)
        .fetch_optional(&self.0)
        .await
        .map(|row| row.flatten())
    }

    /// Reserve the export before any byte is uploaded. Pins the exact
    /// destination in the same compare-and-swap, so a concurrent archive
    /// change or duplicate click loses the race instead of writing twice.
    /// Returns the reserved revision the finish must match.
    pub async fn export_reserve(
        &self,
        scope: &Scope,
        room: &Room,
        destination: &str,
    ) -> Result<Option<i64>> {
        let reserved = sqlx::query_scalar::<_, i64>(
            "UPDATE ticket_channels SET pending='export',export_destination=$1,revision=revision+1,updated_at=$2
             WHERE server_id=$3 AND ticket_id=$4 AND revision=$5 AND state='archived' AND pending IS NULL
             AND exported IS NULL
             RETURNING revision",
        )
        .bind(destination)
        .bind(session::now())
        .bind(scope.server.as_str())
        .bind(&room.id)
        .bind(room.revision)
        .fetch_optional(&self.0)
        .await?;
        Ok(reserved)
    }

    /// Record the verified export exactly once under the matching reservation.
    pub async fn export_finish(
        &self,
        scope: &Scope,
        room: &Room,
        revision: i64,
        receipt: &str,
        transcript: &str,
    ) -> Result<bool> {
        let changed = sqlx::query(
            "UPDATE ticket_channels SET exported=$1,transcript=$2,pending=NULL,revision=revision+1,updated_at=$3
             WHERE server_id=$4 AND ticket_id=$5 AND revision=$6 AND pending='export' AND exported IS NULL",
        )
        .bind(receipt)
        .bind(transcript)
        .bind(session::now())
        .bind(scope.server.as_str())
        .bind(&room.id)
        .bind(revision)
        .execute(&self.0)
        .await?;
        Ok(changed.rows_affected() == 1)
    }

    /// Release the export lock only when no write was ever attempted. An
    /// ambiguous upload keeps pending='export' for manual verification.
    pub async fn export_clear(&self, scope: &Scope, room: &Room, revision: i64) -> Result<bool> {
        let changed = sqlx::query(
            "UPDATE ticket_channels SET pending=NULL,revision=revision+1,updated_at=$1
             WHERE server_id=$2 AND ticket_id=$3 AND revision=$4 AND pending='export' AND exported IS NULL",
        )
        .bind(session::now())
        .bind(scope.server.as_str())
        .bind(&room.id)
        .bind(revision)
        .execute(&self.0)
        .await?;
        Ok(changed.rows_affected() == 1)
    }

    /// Reserve the deletion before the destructive write, so a second
    /// confirmation can never run concurrently. Returns the reserved revision.
    pub async fn delete_reserve(&self, scope: &Scope, room: &Room) -> Result<Option<i64>> {
        let reserved = sqlx::query_scalar::<_, i64>(
            "UPDATE ticket_channels SET pending='delete',revision=revision+1,updated_at=$1
             WHERE server_id=$2 AND ticket_id=$3 AND revision=$4 AND state='archived' AND pending IS NULL
             AND exported IS NOT NULL
             RETURNING revision",
        )
        .bind(session::now())
        .bind(scope.server.as_str())
        .bind(&room.id)
        .bind(room.revision)
        .fetch_optional(&self.0)
        .await?;
        Ok(reserved)
    }

    /// Timed-archive reserve for the retention sweep: like a manual archive
    /// lock, but additionally requiring the expiry still due, the schedule
    /// still armed and the desk template unchanged since approval.
    pub async fn pend_scheduled_archive(
        &self,
        server: &str,
        ticket: &str,
        revision: i64,
        template_revision: i64,
        now: i64,
    ) -> Result<Option<i64>> {
        let reserved = sqlx::query_scalar::<_, i64>(
            "UPDATE ticket_channels SET pending='archive',revision=revision+1,updated_at=$1
             WHERE server_id=$2 AND ticket_id=$3 AND revision=$4 AND state='closed' AND pending IS NULL
             AND delete_after IS NOT NULL AND delete_after<=$5 AND cleanup_next IS NOT NULL
             AND COALESCE((SELECT revision FROM support_desks WHERE server_id=$2),-1)=$6
             RETURNING revision",
        )
        .bind(now)
        .bind(server)
        .bind(ticket)
        .bind(revision)
        .bind(now)
        .bind(template_revision)
        .fetch_optional(&self.0)
        .await?;
        Ok(reserved)
    }

    /// Scheduled deletion reserve: everything the manual reserve checks, plus
    /// the expiry must still be due, the schedule still armed and the support
    /// desk template unchanged since the ticket policy was approved. Any
    /// config edit, disarm or manual action in between loses the race.
    pub async fn delete_reserve_scheduled(
        &self,
        server: &str,
        ticket: &str,
        revision: i64,
        template_revision: i64,
        now: i64,
    ) -> Result<Option<i64>> {
        let reserved = sqlx::query_scalar::<_, i64>(
            "UPDATE ticket_channels SET pending='delete',revision=revision+1,updated_at=$1
             WHERE server_id=$2 AND ticket_id=$3 AND revision=$4 AND state='archived' AND pending IS NULL
             AND exported IS NOT NULL
             AND delete_after IS NOT NULL AND delete_after<=$5 AND cleanup_next IS NOT NULL
             AND COALESCE((SELECT revision FROM support_desks WHERE server_id=$2),-1)=$6
             RETURNING revision",
        )
        .bind(now)
        .bind(server)
        .bind(ticket)
        .bind(revision)
        .bind(now)
        .bind(template_revision)
        .fetch_optional(&self.0)
        .await?;
        Ok(reserved)
    }

    /// Mark the source removed only under the matching delete reservation.
    /// The row keeps its transcript and receipt so the staff role stays
    /// reserved for exported archives.
    pub async fn delete_finish(&self, scope: &Scope, room: &Room, revision: i64) -> Result<bool> {
        let changed = sqlx::query(
            "UPDATE ticket_channels SET state='removed',channel_id=NULL,panel_id=NULL,pending=NULL,delete_after=NULL,cleanup_next=NULL,revision=revision+1,updated_at=$1
             WHERE server_id=$2 AND ticket_id=$3 AND revision=$4 AND pending='delete'",
        )
        .bind(session::now())
        .bind(scope.server.as_str())
        .bind(&room.id)
        .bind(revision)
        .execute(&self.0)
        .await?;
        Ok(changed.rows_affected() == 1)
    }

    /// Guest record change and lock release in one transaction under the
    /// exact reserved revision, so the table never diverges from the channel.
    pub async fn guest_finish(
        &self,
        scope: &Scope,
        room: &Room,
        transition: &str,
        revision: i64,
        change: &GuestChange<'_>,
    ) -> Result<bool> {
        let mut tx = self.0.begin().await?;
        if change.adding {
            sqlx::query(
                "INSERT INTO ticket_channel_guests(server_id,ticket_id,person,added_by,created_at) VALUES ($1,$2,$3,$4,$5) ON CONFLICT DO NOTHING",
            )
            .bind(scope.server.as_str())
            .bind(&room.id)
            .bind(change.person)
            .bind(change.author)
            .bind(session::now())
            .execute(&mut *tx)
            .await?;
        } else {
            sqlx::query(
                "DELETE FROM ticket_channel_guests WHERE server_id=$1 AND ticket_id=$2 AND person=$3",
            )
            .bind(scope.server.as_str())
            .bind(&room.id)
            .bind(change.person)
            .execute(&mut *tx)
            .await?;
        }
        let changed = sqlx::query(
            "UPDATE ticket_channels SET pending=NULL,revision=revision+1,updated_at=$1
             WHERE server_id=$2 AND ticket_id=$3 AND pending=$4 AND revision=$5",
        )
        .bind(session::now())
        .bind(scope.server.as_str())
        .bind(&room.id)
        .bind(transition)
        .bind(revision)
        .execute(&mut *tx)
        .await?;
        if changed.rows_affected() != 1 {
            tx.rollback().await?;
            return Ok(false);
        }
        tx.commit().await?;
        Ok(true)
    }

    /// Cancel every pending automatic-removal schedule for the server when
    /// retention is disabled or reconfigured. Never re-arms: even re-enabling
    /// the same policy leaves existing tickets unscheduled.
    pub async fn cancel_schedules(&self, server: &str, tx: &mut sqlx::AnyConnection) -> Result<()> {
        sqlx::query(
            "UPDATE ticket_channels SET delete_after=NULL,cleanup_next=NULL
             WHERE server_id=$1 AND cleanup_next IS NOT NULL",
        )
        .bind(server)
        .execute(&mut *tx)
        .await?;
        Ok(())
    }

    pub async fn due(
        &self,
        now: i64,
        after: &(i64, String, String),
    ) -> Result<Vec<(i64, String, String, String)>> {
        sqlx::query_as(
            "SELECT cleanup_next,server_id,ticket_id,channel_id FROM ticket_channels
             WHERE cleanup_next<=$1 AND delete_after<=$1 AND pending IS NULL
             AND state IN ('closed','archived') AND channel_id IS NOT NULL
             AND (cleanup_next,server_id,ticket_id)>($2,$3,$4)
             ORDER BY cleanup_next,server_id,ticket_id LIMIT 8",
        )
        .bind(now)
        .bind(after.0)
        .bind(&after.1)
        .bind(&after.2)
        .fetch_all(&self.0)
        .await
    }

    /// Compare-and-swap lease on one due ticket: moves cleanup_next forward so
    /// a second sweeper or a restart cannot pick the same work concurrently.
    pub async fn lease(&self, scope: &Scope, room: &Room, now: i64) -> Result<bool> {
        let changed = sqlx::query(
            "UPDATE ticket_channels SET cleanup_next=$1
             WHERE server_id=$2 AND ticket_id=$3 AND revision=$4 AND delete_after<=$5 AND cleanup_next<=$5 AND pending IS NULL",
        )
        .bind(now.max(session::now()) + SWEEP_LEASE_SECONDS)
        .bind(scope.server.as_str())
        .bind(&room.id)
        .bind(room.revision)
        .bind(now)
        .execute(&self.0)
        .await?;
        Ok(changed.rows_affected() == 1)
    }

    /// Disarm one ticket without touching anything else, used when the policy
    /// or ownership evidence no longer matches the approved schedule.
    pub async fn disarm(&self, scope: &Scope, room: &Room) -> Result<()> {
        sqlx::query(
            "UPDATE ticket_channels SET delete_after=NULL,cleanup_next=NULL
             WHERE server_id=$1 AND ticket_id=$2 AND revision=$3 AND pending IS NULL",
        )
        .bind(scope.server.as_str())
        .bind(&room.id)
        .bind(room.revision)
        .execute(&self.0)
        .await?;
        Ok(())
    }

    // One conditional write releases the reservation and either keeps the sweep backoff or stops retries.
    pub async fn record_delete_rate_limit(
        &self,
        scope: &Scope,
        room: &Room,
        revision: i64,
    ) -> Result<bool> {
        let count = sqlx::query_scalar::<_, i64>(
            "UPDATE ticket_channels SET pending=NULL,revision=revision+1,updated_at=$1,
             delete_rate_limits=delete_rate_limits+1,
             delete_after=CASE WHEN delete_rate_limits+1 >= $5 THEN NULL ELSE delete_after END,
             cleanup_next=CASE WHEN delete_rate_limits+1 >= $5 THEN NULL ELSE cleanup_next END
             WHERE server_id=$2 AND ticket_id=$3 AND revision=$4 AND pending='delete'
             RETURNING delete_rate_limits",
        )
        .bind(session::now())
        .bind(scope.server.as_str())
        .bind(&room.id)
        .bind(revision)
        .bind(MAX_DELETE_RATE_LIMITS)
        .fetch_optional(&self.0)
        .await?;
        if count == Some(MAX_DELETE_RATE_LIMITS) {
            tracing::warn!(ticket = %room.id, "retention stopped: deletion rate-limit budget exhausted");
        }
        Ok(count.is_some())
    }

    pub async fn abandon(&self, scope: &Scope, room: &Room) -> Result<bool> {
        let changed = sqlx::query(
            "UPDATE ticket_channels SET state='removed',channel_id=NULL,panel_id=NULL,pending=NULL,revision=revision+1,updated_at=$1
             WHERE server_id=$2 AND ticket_id=$3 AND revision=$4 AND state IN ('creating','uncertain')",
        )
        .bind(session::now())
        .bind(scope.server.as_str())
        .bind(&room.id)
        .bind(room.revision)
        .execute(&self.0)
        .await?;
        Ok(changed.rows_affected() == 1)
    }
}
