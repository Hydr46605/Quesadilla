mod panel;
mod panel_admin;
#[cfg(test)]
mod panel_tests;
mod panels;

use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use sqlx::{AnyPool, Result};
use tokio::time::timeout;
use torero::commands::PermissionMask as Mask;
use torero::events::{MemberEvent, ServerSnapshot};
use torero::ids::{MatadorId, ServerId};
use torero::{Client, Command, Context, Router};

use super::language::tr;
use super::logbook::Event;
use super::session::{self, Pending, Scope};
use crate::config::ServerSettings;

pub(super) fn command() -> Command {
    Command::chat("roles", "Choose or leave optional server roles privately")
}

pub(super) const BASIC: [(Mask, &str, &str); 7] = [
    (Mask::VIEW_CHANNELS, "View channels", "Vedere i canali"),
    (Mask::SEND_MESSAGES, "Send messages", "Scrivere messaggi"),
    (Mask::READ_HISTORY, "Read history", "Leggere la cronologia"),
    (Mask::ADD_REACTIONS, "Add reactions", "Aggiungere reazioni"),
    (Mask::USE_APP_COMMANDS, "Use commands", "Usare i comandi"),
    (Mask::CONNECT, "Join voice", "Entrare in vocale"),
    (Mask::SPEAK, "Speak", "Parlare"),
];

#[derive(Clone, PartialEq, Serialize, Deserialize)]
struct Rule {
    role: MatadorId,
    name: String,
    mask: u64,
    owner: MatadorId,
    automatic: bool,
}

impl Rule {
    fn inspect(
        server: &ServerSnapshot,
        id: &ServerId,
        role: &MatadorId,
        automatic: bool,
    ) -> Option<Self> {
        let allowed = BASIC
            .iter()
            .fold(Mask::zero(), |bits, (flag, _, _)| bits | *flag);
        let mask = server.roles()?.get(role)?.as_ref()?.bits();
        let name = server.role_name(role)?;
        if role.as_str() == id.as_str()
            || server.role_position(role)? <= 0
            || server.role_has_overwrites(role)?
            || mask & !allowed.bits() != 0
            || (!automatic && mask != 0)
            || name.chars().count() > 64
            || matches!(name.to_lowercase().as_str(), "everyone" | "@everyone")
        {
            return None;
        }
        Some(Self {
            role: role.clone(),
            name: name.into(),
            mask,
            owner: server.owner_id()?.clone(),
            automatic,
        })
    }

    fn current(&self, server: &ServerSnapshot, id: &ServerId) -> bool {
        Self::inspect(server, id, &self.role, self.automatic).as_ref() == Some(self)
    }

    fn permissions(&self) -> String {
        if self.mask == 0 {
            return tr("None", "Nessuno").to_owned();
        }
        BASIC
            .iter()
            .filter(|(flag, _, _)| self.mask & flag.bits() != 0)
            .map(|(_, en, it)| tr(en, it))
            .collect::<Vec<_>>()
            .join(", ")
    }
}

#[derive(Default)]
struct Policy {
    revision: i64,
    rules: Vec<Rule>,
}

pub(super) async fn automatic_count(pool: &AnyPool, server: &ServerId) -> Result<usize> {
    Ok(Policy::load(pool, server)
        .await?
        .rules
        .iter()
        .filter(|rule| rule.automatic)
        .count())
}

pub(super) async fn offered(pool: &AnyPool, server: &ServerId, role: &MatadorId) -> Result<bool> {
    Ok(Policy::load(pool, server)
        .await?
        .rules
        .iter()
        .any(|rule| &rule.role == role))
}

pub(super) async fn offered_roles(pool: &AnyPool, server: &ServerId) -> Result<Vec<MatadorId>> {
    Ok(Policy::load(pool, server)
        .await?
        .rules
        .into_iter()
        .map(|r| r.role)
        .collect())
}

impl Policy {
    async fn load(pool: &AnyPool, id: &ServerId) -> Result<Self> {
        let row = sqlx::query_as::<_, (i64, String)>(
            "SELECT revision,rules FROM role_settings WHERE server_id=$1",
        )
        .bind(id.as_str())
        .fetch_optional(pool)
        .await?;
        let Some((revision, body)) = row else {
            return Ok(Self::default());
        };
        let rules = serde_json::from_str(&body)
            .map_err(|_| sqlx::Error::Protocol("invalid role policy".into()))?;
        Ok(Self { revision, rules })
    }

    async fn save(&self, pool: &AnyPool, id: &ServerId) -> Result<bool> {
        let body = serde_json::to_string(&self.rules)
            .map_err(|_| sqlx::Error::Protocol("invalid role policy".into()))?;
        let changed=sqlx::query("INSERT INTO role_settings(server_id,rules,revision) VALUES ($1,$2,1)
            ON CONFLICT(server_id) DO UPDATE SET rules=excluded.rules,revision=role_settings.revision+1
            WHERE role_settings.revision=$3")
            .bind(id.as_str()).bind(body).bind(self.revision).execute(pool).await?;
        Ok(changed.rows_affected() == 1)
    }
}

struct Roles {
    pool: AnyPool,
    settings: Arc<ServerSettings>,
    client: Client,
    pending: Pending<panel::Review>,
    panel_pending: Pending<panel_admin::Draft>,
}

pub(super) fn register(
    router: &mut Router,
    settings: Arc<ServerSettings>,
    pool: AnyPool,
    client: Client,
) -> torero::Result<()> {
    let languages = settings.languages.clone();
    let roles = Arc::new(Roles {
        pool,
        settings,
        client,
        pending: Pending::new(),
        panel_pending: Pending::new(),
    });
    let handler = languages.wrap(move |ctx: Context| {
        let roles = roles.clone();
        async move {
            let Some(scope) = Scope::current(&ctx, &roles.settings) else {
                return Ok(session::denied());
            };
            Ok(
                match timeout(Duration::from_secs(3), roles.handle(&ctx, &scope)).await {
                    Ok(Ok(reply)) => reply,
                    _ => session::uncertain(),
                },
            )
        }
    });
    router.command(command(), handler.clone())?;
    router.button("roles", handler.clone())?;
    router.menu("roles", handler.clone())?;
    router.form("roles", handler)?;
    Ok(())
}

struct Assignment<'a> {
    server: &'a ServerId,
    person: &'a MatadorId,
    rule: &'a Rule,
    revision: i64,
    add: bool,
}

impl Assignment<'_> {
    fn eligible(&self, settings: &ServerSettings) -> bool {
        let admins = &settings.admins;
        let Some(server) = admins.directory.server(self.server) else {
            return false;
        };
        let Some(bot) = admins.directory.bot_id() else {
            return false;
        };
        bot != *self.person
            && server.member_is_bot(self.person) == Some(false)
            && server
                .member_roles(self.person)
                .is_some_and(|list| list.contains(&self.rule.role) != self.add)
            && self.rule.current(&server, self.server)
            && settings.servers().is_none_or(|_| {
                admins
                    .assignees(self.server)
                    .any(|id| id == self.rule.owner.as_str())
            })
    }

    async fn apply(
        &self,
        pool: &AnyPool,
        settings: &ServerSettings,
        client: &Client,
    ) -> Result<&'static str> {
        let action = if self.rule.automatic {
            "join"
        } else if self.add {
            "add"
        } else {
            "leave"
        };
        let id = self.server.as_str();
        let mut tx = pool.begin().await?;
        let Some(sequence)=sqlx::query_scalar::<_,i64>(
            "UPDATE role_settings SET last_event=last_event+1 WHERE server_id=$1 AND revision=$2 RETURNING last_event")
            .bind(id).bind(self.revision).fetch_optional(&mut *tx).await? else{return Ok("blocked")};
        // Reserve the log entry first so a lost HTTP response never looks like success.
        sqlx::query(
            "INSERT INTO role_events(server_id,sequence,person,label,action,outcome,happened)
            VALUES ($1,$2,$3,$4,$5,'unknown',$6)",
        )
        .bind(id)
        .bind(sequence)
        .bind(self.person.as_str())
        .bind(&self.rule.name)
        .bind(action)
        .bind(session::now())
        .execute(&mut *tx)
        .await?;
        sqlx::query("DELETE FROM role_events WHERE server_id=$1 AND sequence<=$2")
            .bind(id)
            .bind(sequence - 50)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        let outcome = if !self.eligible(settings)
            || super::guard::reserved(pool, self.server, &self.rule.role).await?
            || crate::app::tickets::staff_role_reserved(pool, self.server, &self.rule.role).await?
            || (self.add && super::guard::frozen(pool, self.server).await?)
        {
            "blocked"
        } else {
            let server = client.server(self.server);
            let member = server.member(self.person.clone());
            let write = async {
                if self.add {
                    member.grant_role(&self.rule.role).await
                } else {
                    member.revoke_role(&self.rule.role).await
                }
            };
            match timeout(Duration::from_secs(2), write).await {
                Ok(Ok(())) => "ok",
                Ok(Err(torero::Error::MatadorApi { status: 403, .. })) => "refused",
                _ => "unknown",
            }
        };
        sqlx::query("UPDATE role_events SET outcome=$1 WHERE server_id=$2 AND sequence=$3")
            .bind(outcome)
            .bind(id)
            .bind(sequence)
            .execute(pool)
            .await?;
        if outcome == "ok" {
            let kind = if self.add { Event::Add } else { Event::Remove };
            settings.logbook.send(
                self.server,
                kind,
                Some(self.person),
                Some(&self.rule.role),
                action,
            );
        }
        Ok(outcome)
    }
}

pub(super) async fn joined(
    pool: &AnyPool,
    settings: &ServerSettings,
    client: &Client,
    member: &MemberEvent,
) {
    let Ok(policy) = Policy::load(pool, &member.server_id).await else {
        tracing::warn!("role policy unavailable");
        return;
    };
    for rule in policy.rules.iter().filter(|r| r.automatic) {
        let assignment = Assignment {
            server: &member.server_id,
            person: &member.user_id,
            rule,
            revision: policy.revision,
            add: true,
        };
        if assignment.apply(pool, settings, client).await.is_err() {
            tracing::warn!("could not record join role");
            break;
        }
    }
}
