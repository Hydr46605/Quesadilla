use sqlx::{Any, AnyPool, Result, Transaction};

use super::{Action, Intake, Scope, session};

pub(super) struct Ticket {
    pub id: String,
    pub requester: String,
    pub subject: String,
    pub assigned: Option<String>,
    pub closed: bool,
    pub waiting: bool,
    pub updated: i64,
    pub revision: i64,
    pub category: i64,
    pub category_name: String,
    pub priority: i64,
    pub number: Option<i64>,
    pub rating: Option<i64>,
}

type Row = (
    String,
    String,
    String,
    Option<String>,
    i64,
    i64,
    i64,
    i64,
    i64,
    String,
    i64,
    Option<i64>,
    Option<i64>,
);

impl From<Row> for Ticket {
    fn from(
        (
            id,
            requester,
            subject,
            assigned,
            closed,
            waiting,
            updated,
            revision,
            category,
            category_name,
            priority,
            number,
            rating,
        ): Row,
    ) -> Self {
        Self {
            id,
            requester,
            subject,
            assigned,
            closed: closed == 1,
            waiting: waiting == 1,
            updated,
            revision,
            category,
            category_name,
            priority,
            number,
            rating,
        }
    }
}

pub(super) type Entry = (String, String, String, i64);
pub(super) struct Tickets(pub AnyPool);

impl Tickets {
    pub async fn counts(&self, scope: &Scope) -> Result<(i64, i64, i64, i64, i64)> {
        sqlx::query_as(
            "SELECT COUNT(*), COUNT(*) FILTER (WHERE waiting_staff=1),
             COUNT(*) FILTER (WHERE assigned IS NULL), COUNT(*) FILTER (WHERE assigned=$2),
             COUNT(*) FILTER (WHERE priority=2) FROM tickets WHERE server_id=$1 AND closed=0",
        )
        .bind(scope.server.as_str())
        .bind(scope.person.as_str())
        .fetch_one(&self.0)
        .await
    }

    pub async fn waiting(&self, scope: &Scope) -> Result<i64> {
        sqlx::query_scalar(
            "SELECT COUNT(*) FROM tickets WHERE server_id=$1 AND closed=0 AND waiting_staff=1",
        )
        .bind(scope.server.as_str())
        .fetch_one(&self.0)
        .await
    }
    pub async fn policy(&self, scope: &Scope) -> Result<(bool, i64)> {
        let (enabled, rev) = sqlx::query_as::<_, (i64, i64)>(
            "SELECT accepting,revision FROM ticket_settings WHERE server_id=$1",
        )
        .bind(scope.server.as_str())
        .fetch_optional(&self.0)
        .await?
        .unwrap_or((1, 0));
        Ok((enabled == 1, rev))
    }

    pub async fn intake(&self, scope: &Scope, rev: i64) -> Result<bool> {
        let changed = if rev == 0 {
            sqlx::query("INSERT INTO ticket_settings(server_id,accepting,revision) VALUES ($1,0,1) ON CONFLICT DO NOTHING")
                .bind(scope.server.as_str()).execute(&self.0).await?
        } else {
            sqlx::query("UPDATE ticket_settings SET accepting=1-accepting,revision=revision+1 WHERE server_id=$1 AND revision=$2")
                .bind(scope.server.as_str()).bind(rev).execute(&self.0).await?
        };
        Ok(changed.rows_affected() == 1)
    }

    pub async fn find(&self, scope: &Scope, id: &str, staff: bool) -> Result<Option<Ticket>> {
        let ticket = sqlx::query_as::<_, Row>(
            "SELECT ticket_id,requester,subject,assigned,closed,waiting_staff,updated_at,revision,
             category,category_name,priority,case_number,rating
             FROM tickets WHERE server_id=$1 AND ticket_id=$2 AND (requester=$3 OR $4=1)",
        )
        .bind(scope.server.as_str())
        .bind(id)
        .bind(scope.person.as_str())
        .bind(i64::from(staff))
        .fetch_optional(&self.0)
        .await?;
        Ok(ticket.map(Ticket::from))
    }

    pub async fn list(
        &self,
        scope: &Scope,
        mode: &str,
        closed: bool,
        page: u32,
    ) -> Result<Vec<Ticket>> {
        let rows = sqlx::query_as::<_, Row>(
            "SELECT ticket_id,requester,subject,assigned,closed,waiting_staff,updated_at,revision,
             category,category_name,priority,case_number,rating
             FROM tickets WHERE server_id=$1 AND closed=$2 AND
             (($4='mine' AND requester=$3) OR $4='queue' OR ($4='assigned' AND assigned=$3)
             OR ($4='free' AND assigned IS NULL) OR ($4='waiting' AND waiting_staff=1)
             OR ($4='urgent' AND priority=2) OR ($6>=0 AND category=$6))
             ORDER BY CASE WHEN closed=0 AND $4<>'mine' THEN priority ELSE 0 END DESC,
             updated_at DESC,ticket_id DESC LIMIT 6 OFFSET $5",
        )
        .bind(scope.server.as_str())
        .bind(i64::from(closed))
        .bind(scope.person.as_str())
        .bind(mode)
        .bind(i64::from(page) * 5)
        .bind(
            mode.strip_prefix('c')
                .and_then(|s| s.parse::<i64>().ok())
                .unwrap_or(-1),
        )
        .fetch_all(&self.0)
        .await?;
        Ok(rows.into_iter().map(Ticket::from).collect())
    }

    pub async fn entries(&self, scope: &Scope, ticket: &Ticket, page: u32) -> Result<Vec<Entry>> {
        sqlx::query_as("SELECT actor,event,body,created_at FROM ticket_entries
            WHERE server_id=$1 AND ticket_id=$2 AND revision<=$3 ORDER BY revision DESC LIMIT 5 OFFSET $4")
            .bind(scope.server.as_str()).bind(&ticket.id).bind(ticket.revision).bind(i64::from(page)*4)
            .fetch_all(&self.0).await
    }

    pub async fn create(
        &self,
        scope: &Scope,
        id: &str,
        subject: &str,
        body: &str,
        intake: &Intake,
    ) -> Result<bool> {
        let mut tx = self.0.begin().await?;
        let now = session::now();
        let number=sqlx::query_scalar::<_,i64>(
            "INSERT INTO ticket_counters(server_id,last_number) VALUES ($1,1)
             ON CONFLICT(server_id) DO UPDATE SET last_number=ticket_counters.last_number+1 RETURNING last_number"
        ).bind(scope.server.as_str()).fetch_one(&mut *tx).await?;
        let inserted = sqlx::query(
            "INSERT INTO tickets(server_id,ticket_id,requester,subject,updated_at,category,category_name,case_number)
             SELECT $1,$2,$3,$4,$5,$6,$7,$8 WHERE NOT EXISTS
             (SELECT 1 FROM ticket_settings WHERE server_id=$1 AND accepting=0)
             AND COALESCE((SELECT revision FROM support_desks WHERE server_id=$1),0)=$9
             ON CONFLICT DO NOTHING",
        )
        .bind(scope.server.as_str())
        .bind(id)
        .bind(scope.person.as_str())
        .bind(subject)
        .bind(now)
        .bind(intake.slot as i64).bind(&intake.topic.label).bind(number).bind(intake.version)
        .execute(&mut *tx)
        .await?;
        if inserted.rows_affected() != 1 {
            return Ok(false);
        }
        append(&mut tx, scope, id, 1, Action::Message(body), now).await?;
        tx.commit().await?;
        Ok(true)
    }

    pub async fn change(&self, scope: &Scope, ticket: &Ticket, action: Action<'_>) -> Result<bool> {
        let mut tx = self.0.begin().await?;
        if !scope.admin && !ticket.requester(scope) {
            // Serialize delegated writes with access revocation and reassignment.
            let current = sqlx::query_scalar::<_, String>(
                "UPDATE support_desks SET revision=revision WHERE server_id=$1 RETURNING template",
            )
            .bind(scope.server.as_str())
            .fetch_optional(&mut *tx)
            .await?;
            if !current
                .and_then(|json| serde_json::from_str::<super::Template>(&json).ok())
                .is_some_and(|desk| desk.agent(scope))
            {
                return Ok(false);
            }
        }
        if let Action::Answer(article) = action {
            let current=sqlx::query("UPDATE server_faq SET revision=revision WHERE server_id=$1 AND article=$2 AND revision=$3 AND published=1")
                .bind(scope.server.as_str()).bind(&article.id).bind(article.revision).execute(&mut *tx).await?;
            if current.rows_affected() != 1 {
                return Ok(false);
            }
        }
        let now = session::now();
        let actor = scope.person.as_str();
        let assigned = match action {
            Action::Claim => Some(actor),
            Action::Release | Action::Reopen => None,
            _ => ticket.assigned.as_deref(),
        };
        let waiting = match action {
            Action::Message(_) => ticket.requester == actor,
            Action::Answer(_) => false,
            Action::Reopen | Action::Release => true,
            _ => ticket.waiting,
        };
        let changed=sqlx::query("UPDATE tickets SET assigned=$1,closed=$2,waiting_staff=$3,updated_at=$4,revision=revision+1,
            rating=CASE WHEN closed=1 THEN NULL ELSE rating END
            WHERE server_id=$5 AND ticket_id=$6 AND revision=$7 AND
            (closed=0 OR NOT EXISTS (SELECT 1 FROM ticket_settings WHERE server_id=$5 AND accepting=0))")
            .bind(assigned).bind(i64::from(matches!(action,Action::Close))).bind(i64::from(waiting)).bind(now)
            .bind(scope.server.as_str()).bind(&ticket.id).bind(ticket.revision)
            .execute(&mut *tx).await;
        match changed {
            Err(sqlx::Error::Database(e)) if e.is_unique_violation() => return Ok(false),
            Ok(r) if r.rows_affected() != 1 => return Ok(false),
            Err(e) => return Err(e),
            _ => {}
        }
        append(&mut tx, scope, &ticket.id, ticket.revision + 1, action, now).await?;
        tx.commit().await?;
        Ok(true)
    }
}

pub(super) async fn append(
    tx: &mut Transaction<'_, Any>,
    scope: &Scope,
    id: &str,
    revision: i64,
    action: Action<'_>,
    now: i64,
) -> Result<()> {
    let body = match action {
        Action::Message(text) => text,
        Action::Answer(article) => &article.answer,
        _ => "",
    };
    sqlx::query(
        "INSERT INTO ticket_entries(server_id,ticket_id,revision,actor,event,body,created_at)
        VALUES ($1,$2,$3,$4,$5,$6,$7)",
    )
    .bind(scope.server.as_str())
    .bind(id)
    .bind(revision)
    .bind(scope.person.as_str())
    .bind(action.key())
    .bind(body)
    .bind(now)
    .execute(&mut **tx)
    .await?;
    Ok(())
}
