use sqlx::{Any, AnyPool, Result, Transaction};

use super::{Action, Scope, session};

pub(super) struct Ticket {
    pub id: String,
    pub requester: String,
    pub subject: String,
    pub assigned: Option<String>,
    pub closed: bool,
    pub waiting: bool,
    pub updated: i64,
    pub revision: i64,
}

type Row = (String, String, String, Option<String>, i64, i64, i64, i64);

impl From<Row> for Ticket {
    fn from((id, requester, subject, assigned, closed, waiting, updated, revision): Row) -> Self {
        Self {
            id,
            requester,
            subject,
            assigned,
            closed: closed == 1,
            waiting: waiting == 1,
            updated,
            revision,
        }
    }
}

pub(super) type Entry = (String, String, String, i64);
pub(super) struct Tickets(pub AnyPool);

impl Tickets {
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
            "SELECT ticket_id,requester,subject,assigned,closed,waiting_staff,updated_at,revision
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
        staff: bool,
        closed: bool,
        page: u32,
    ) -> Result<Vec<Ticket>> {
        let rows = sqlx::query_as::<_, Row>(
            "SELECT ticket_id,requester,subject,assigned,closed,waiting_staff,updated_at,revision
             FROM tickets WHERE server_id=$1 AND closed=$2 AND (requester=$3 OR $4=1)
             ORDER BY updated_at DESC,ticket_id DESC LIMIT 6 OFFSET $5",
        )
        .bind(scope.server.as_str())
        .bind(i64::from(closed))
        .bind(scope.person.as_str())
        .bind(i64::from(staff))
        .bind(i64::from(page) * 5)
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

    pub async fn create(&self, scope: &Scope, id: &str, subject: &str, body: &str) -> Result<bool> {
        let mut tx = self.0.begin().await?;
        let now = session::now();
        let inserted = sqlx::query(
            "INSERT INTO tickets(server_id,ticket_id,requester,subject,updated_at)
             SELECT $1,$2,$3,$4,$5 WHERE NOT EXISTS
             (SELECT 1 FROM ticket_settings WHERE server_id=$1 AND accepting=0)
             ON CONFLICT DO NOTHING",
        )
        .bind(scope.server.as_str())
        .bind(id)
        .bind(scope.person.as_str())
        .bind(subject)
        .bind(now)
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
        let now = session::now();
        let actor = scope.person.as_str();
        let assigned = match action {
            Action::Claim => Some(actor),
            Action::Release | Action::Reopen => None,
            _ => ticket.assigned.as_deref(),
        };
        let waiting = match action {
            Action::Message(_) => ticket.requester == actor,
            Action::Reopen | Action::Release => true,
            _ => ticket.waiting,
        };
        let changed=sqlx::query("UPDATE tickets SET assigned=$1,closed=$2,waiting_staff=$3,updated_at=$4,revision=revision+1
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

async fn append(
    tx: &mut Transaction<'_, Any>,
    scope: &Scope,
    id: &str,
    revision: i64,
    action: Action<'_>,
    now: i64,
) -> Result<()> {
    let body = if let Action::Message(text) = action {
        text
    } else {
        ""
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
