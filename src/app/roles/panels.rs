use std::collections::HashSet;
use std::time::Duration;

use futures_util::future::join_all;
use serde::{Deserialize, Serialize};
use sqlx::{AnyPool, Result};
use tokio::time::timeout;
use torero::commands::PermissionMask as Mask;
use torero::components::{Button, Card, Menu, MenuChoice};
use torero::events::{InteractionKind, ServerSnapshot};
use torero::ids::{MatadorId, ServerId};
use torero::messages::MessagePayload;
use torero::{Context, Reply};

use super::{Policy, Roles, tr};
use crate::app::logbook::Event;
use crate::app::session::{self, Scope};
use crate::app::ui;

pub(super) const MAX_PANELS_PER_SERVER: usize = 50;
pub(super) const MAX_ROLES_PER_PANEL: usize = 25;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PanelMode {
    Toggle,
    Select,
    Exclusive,
}

impl PanelMode {
    pub(super) fn key(self) -> &'static str {
        match self {
            Self::Toggle => "toggle",
            Self::Select => "select",
            Self::Exclusive => "exclusive",
        }
    }

    fn parse(value: &str) -> Result<Self> {
        match value {
            "toggle" => Ok(Self::Toggle),
            "select" => Ok(Self::Select),
            "exclusive" => Ok(Self::Exclusive),
            _ => Err(sqlx::Error::Protocol("invalid role panel mode".into())),
        }
    }

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Toggle => tr("Toggle buttons", "Pulsanti attiva/disattiva"),
            Self::Select => tr("Multi-select menu", "Menu a selezione multipla"),
            Self::Exclusive => tr("Exclusive group", "Gruppo esclusivo"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PanelState {
    Active,
    Paused,
    Uncertain,
    Removed,
}

impl PanelState {
    pub(super) fn key(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Paused => "paused",
            Self::Uncertain => "uncertain",
            Self::Removed => "removed",
        }
    }

    fn parse(value: &str) -> Result<Self> {
        match value {
            "active" => Ok(Self::Active),
            "paused" => Ok(Self::Paused),
            "uncertain" => Ok(Self::Uncertain),
            "removed" => Ok(Self::Removed),
            _ => Err(sqlx::Error::Protocol("invalid role panel state".into())),
        }
    }

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Active => tr("Active", "Attivo"),
            Self::Paused => tr("Paused", "In pausa"),
            Self::Uncertain => tr("Check needed", "Da verificare"),
            Self::Removed => tr("Removed", "Rimosso"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct RolePanel {
    pub server: ServerId,
    pub id: String,
    pub channel: MatadorId,
    pub message: Option<MatadorId>,
    pub owner: MatadorId,
    pub mode: PanelMode,
    pub title: String,
    pub body: String,
    pub picture: Option<String>,
    pub color: Option<String>,
    pub state: PanelState,
    pub revision: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct RiskRule {
    pub channel: String,
    pub allow: u64,
    pub deny: u64,
}

/// Exact role-risk evidence approved by the owner. Any later permission or
/// overwrite drift makes clicks refuse the panel instead of silently widening
/// the approved self-service grant.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct RoleRisk {
    pub base: u64,
    pub overwrites: Vec<RiskRule>,
}

impl RoleRisk {
    pub(super) fn inspect(server: &ServerSnapshot, role: &MatadorId) -> Option<Self> {
        let base = server.roles()?.get(role).copied().flatten()?.bits();
        let channels = server.channel_ids()?;
        let mut overwrites = Vec::new();
        for channel in channels {
            let bits = server.role_overwrite(channel, role)?;
            if bits.allow.bits() != 0 || bits.deny.bits() != 0 {
                overwrites.push(RiskRule {
                    channel: channel.as_str().to_owned(),
                    allow: bits.allow.bits(),
                    deny: bits.deny.bits(),
                });
            }
        }
        overwrites.sort_by(|a, b| a.channel.cmp(&b.channel));
        Some(Self { base, overwrites })
    }

    pub(super) fn critical_powers(&self) -> Vec<&'static str> {
        const CRITICAL: [(Mask, &str, &str); 16] = [
            (Mask::ADMINISTRATOR, "Administrator", "Amministratore"),
            (Mask::MANAGE_SERVER, "Manage server", "Gestire il server"),
            (Mask::MANAGE_ROLES, "Manage roles", "Gestire i ruoli"),
            (Mask::MANAGE_CHANNELS, "Manage channels", "Gestire i canali"),
            (Mask::KICK_MEMBERS, "Kick members", "Espellere membri"),
            (Mask::BAN_MEMBERS, "Ban members", "Bannare membri"),
            (
                Mask::TIME_OUT_MEMBERS,
                "Time out members",
                "Silenziare membri",
            ),
            (Mask::VIEW_AUDIT_LOG, "View audit log", "Vedere il registro"),
            (
                Mask::MANAGE_WEBHOOKS,
                "Manage webhooks",
                "Gestire i webhook",
            ),
            (
                Mask::MANAGE_MESSAGES,
                "Manage messages",
                "Gestire i messaggi",
            ),
            (
                Mask::MENTION_EVERYONE,
                "Mention everyone",
                "Menzionare tutti",
            ),
            (Mask::MUTE_MEMBERS, "Mute members", "Disattivare audio"),
            (Mask::MOVE_MEMBERS, "Move members", "Spostare membri"),
            (Mask::MANAGE_EVENTS, "Manage events", "Gestire gli eventi"),
            (
                Mask::MANAGE_NICKNAMES,
                "Manage nicknames",
                "Gestire i soprannomi",
            ),
            (Mask::CREATE_INVITES, "Create invites", "Crea inviti"),
        ];
        let mut labels = CRITICAL
            .iter()
            .filter(|(flag, _, _)| self.base & flag.bits() != 0)
            .map(|(_, en, it)| tr(en, it))
            .collect::<Vec<_>>();
        let standard = super::BASIC
            .iter()
            .fold(
                Mask::EMBED_LINKS | Mask::ATTACH_FILES | Mask::SHARE_SCREEN_AND_CAMERA,
                |bits, (flag, _, _)| bits | *flag,
            )
            .bits();
        let known = CRITICAL
            .iter()
            .fold(standard, |mask, (flag, _, _)| mask | flag.bits());
        if self.base & !known != 0 {
            labels.push(tr(
                "Unknown or additional permissions",
                "Permessi sconosciuti o aggiuntivi",
            ));
        }
        labels
    }

    pub(super) fn critical(&self) -> bool {
        !self.critical_powers().is_empty() || !self.overwrites.is_empty()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct PanelItem {
    pub role: MatadorId,
    pub label: String,
    pub risk: RoleRisk,
    pub position: i64,
}

fn decode_panel(row: sqlx::any::AnyRow) -> Result<RolePanel> {
    use sqlx::Row;

    let server: String = row.try_get("server_id")?;
    let channel: String = row.try_get("channel_id")?;
    let owner: String = row.try_get("owner_id")?;
    let message: Option<String> = row.try_get("message_id")?;
    let invalid = || sqlx::Error::Protocol("invalid role panel row".into());
    Ok(RolePanel {
        server: ServerId::parse(&server).map_err(|_| invalid())?,
        id: row.try_get("panel_id")?,
        channel: MatadorId::parse(&channel).map_err(|_| invalid())?,
        message: message
            .as_deref()
            .map(MatadorId::parse)
            .transpose()
            .map_err(|_| invalid())?,
        owner: MatadorId::parse(&owner).map_err(|_| invalid())?,
        mode: PanelMode::parse(row.try_get("mode")?)?,
        title: row.try_get("title")?,
        body: row.try_get("body")?,
        picture: row.try_get("picture")?,
        color: row.try_get("color")?,
        state: PanelState::parse(row.try_get("state")?)?,
        revision: row.try_get("revision")?,
    })
}

fn decode_item(row: sqlx::any::AnyRow) -> Result<PanelItem> {
    use sqlx::Row;

    let role: String = row.try_get("role_id")?;
    let risk: String = row.try_get("risk")?;
    let invalid = || sqlx::Error::Protocol("invalid role panel item".into());
    Ok(PanelItem {
        role: MatadorId::parse(&role).map_err(|_| invalid())?,
        label: row.try_get("label")?,
        risk: serde_json::from_str(&risk).map_err(|_| invalid())?,
        position: row.try_get("position")?,
    })
}

pub(super) struct PanelStore(pub AnyPool);

impl PanelStore {
    pub(super) async fn count(&self, server: &ServerId) -> Result<usize> {
        let count = sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM role_panels WHERE server_id=$1 AND state!='removed'",
        )
        .bind(server.as_str())
        .fetch_one(&self.0)
        .await?;
        Ok(count as usize)
    }

    pub(super) async fn list(&self, server: &ServerId) -> Result<Vec<RolePanel>> {
        let rows = sqlx::query(
            "SELECT server_id,panel_id,channel_id,message_id,owner_id,mode,title,body,picture,color,state,revision
             FROM role_panels WHERE server_id=$1 AND state!='removed' ORDER BY created_at,panel_id LIMIT 50",
        )
        .bind(server.as_str())
        .fetch_all(&self.0)
        .await?;
        rows.into_iter().map(decode_panel).collect()
    }

    pub(super) async fn get(
        &self,
        server: &ServerId,
        panel: &str,
    ) -> Result<Option<(RolePanel, Vec<PanelItem>)>> {
        let row = sqlx::query(
            "SELECT server_id,panel_id,channel_id,message_id,owner_id,mode,title,body,picture,color,state,revision
             FROM role_panels WHERE server_id=$1 AND panel_id=$2",
        )
        .bind(server.as_str())
        .bind(panel)
        .fetch_optional(&self.0)
        .await?;
        let Some(panel) = row.map(decode_panel).transpose()? else {
            return Ok(None);
        };
        let rows = sqlx::query(
            "SELECT role_id,label,risk,position FROM role_panel_items
             WHERE server_id=$1 AND panel_id=$2 ORDER BY position,role_id LIMIT 25",
        )
        .bind(server.as_str())
        .bind(&panel.id)
        .fetch_all(&self.0)
        .await?;
        let items = rows
            .into_iter()
            .map(decode_item)
            .collect::<Result<Vec<_>>>()?;
        Ok(Some((panel, items)))
    }

    async fn insert_items(
        tx: &mut sqlx::Transaction<'_, sqlx::Any>,
        panel: &RolePanel,
        items: &[PanelItem],
        now: i64,
    ) -> Result<()> {
        for item in items {
            let risk = serde_json::to_string(&item.risk)
                .map_err(|_| sqlx::Error::Protocol("invalid role panel risk".into()))?;
            sqlx::query(
                "INSERT INTO role_panel_items(server_id,panel_id,role_id,label,risk,position,created_at)
                 VALUES ($1,$2,$3,$4,$5,$6,$7)",
            )
            .bind(panel.server.as_str())
            .bind(&panel.id)
            .bind(item.role.as_str())
            .bind(&item.label)
            .bind(risk)
            .bind(item.position)
            .bind(now)
            .execute(&mut **tx)
            .await?;
        }
        Ok(())
    }

    pub(super) async fn create(
        &self,
        panel: &RolePanel,
        items: &[PanelItem],
        now: i64,
    ) -> Result<bool> {
        let mut tx = self.0.begin().await?;
        let result = sqlx::query(
            "INSERT INTO role_panels(server_id,panel_id,channel_id,message_id,owner_id,mode,title,body,picture,color,state,revision,created_at,updated_at)
             VALUES ($1,$2,$3,NULL,$4,$5,$6,$7,$8,$9,'paused',1,$10,$10)
             ON CONFLICT(server_id,panel_id) DO NOTHING",
        )
        .bind(panel.server.as_str())
        .bind(&panel.id)
        .bind(panel.channel.as_str())
        .bind(panel.owner.as_str())
        .bind(panel.mode.key())
        .bind(&panel.title)
        .bind(&panel.body)
        .bind(panel.picture.as_deref())
        .bind(panel.color.as_deref())
        .bind(now)
        .execute(&mut *tx)
        .await?;
        if result.rows_affected() != 1 {
            tx.rollback().await?;
            return Ok(false);
        }
        Self::insert_items(&mut tx, panel, items, now).await?;
        tx.commit().await?;
        Ok(true)
    }

    /// Replace configuration and items atomically, incrementing the public
    /// component revision before any edit is attempted on Matador.
    pub(super) async fn replace(
        &self,
        panel: &RolePanel,
        items: &[PanelItem],
        expected_revision: i64,
        now: i64,
    ) -> Result<bool> {
        let mut tx = self.0.begin().await?;
        let result = sqlx::query(
            "UPDATE role_panels SET channel_id=$3,owner_id=$4,mode=$5,title=$6,body=$7,picture=$8,color=$9,state='paused',revision=revision+1,updated_at=$10
             WHERE server_id=$1 AND panel_id=$2 AND revision=$11 AND state!='removed'",
        )
        .bind(panel.server.as_str())
        .bind(&panel.id)
        .bind(panel.channel.as_str())
        .bind(panel.owner.as_str())
        .bind(panel.mode.key())
        .bind(&panel.title)
        .bind(&panel.body)
        .bind(panel.picture.as_deref())
        .bind(panel.color.as_deref())
        .bind(now)
        .bind(expected_revision)
        .execute(&mut *tx)
        .await?;
        if result.rows_affected() != 1 {
            tx.rollback().await?;
            return Ok(false);
        }
        sqlx::query("DELETE FROM role_panel_items WHERE server_id=$1 AND panel_id=$2")
            .bind(panel.server.as_str())
            .bind(&panel.id)
            .execute(&mut *tx)
            .await?;
        Self::insert_items(&mut tx, panel, items, now).await?;
        tx.commit().await?;
        Ok(true)
    }

    pub(super) async fn set_state(
        &self,
        panel: &RolePanel,
        state: PanelState,
        now: i64,
    ) -> Result<bool> {
        let result = sqlx::query(
            "UPDATE role_panels SET state=$3,updated_at=$4 WHERE server_id=$1 AND panel_id=$2 AND revision=$5 AND state!='removed'",
        )
        .bind(panel.server.as_str())
        .bind(&panel.id)
        .bind(state.key())
        .bind(now)
        .bind(panel.revision)
        .execute(&self.0)
        .await?;
        Ok(result.rows_affected() == 1)
    }

    pub(super) async fn attach_message(
        &self,
        panel: &RolePanel,
        message: &MatadorId,
        now: i64,
    ) -> Result<bool> {
        let result = sqlx::query(
            "UPDATE role_panels SET message_id=$3,state='active',updated_at=$4
             WHERE server_id=$1 AND panel_id=$2 AND revision=$5 AND state!='removed'",
        )
        .bind(panel.server.as_str())
        .bind(&panel.id)
        .bind(message.as_str())
        .bind(now)
        .bind(panel.revision)
        .execute(&self.0)
        .await?;
        Ok(result.rows_affected() == 1)
    }

    pub(super) async fn mark_removed(&self, panel: &RolePanel, now: i64) -> Result<bool> {
        let result = sqlx::query(
            "UPDATE role_panels SET state='removed',updated_at=$3
             WHERE server_id=$1 AND panel_id=$2 AND revision=$4",
        )
        .bind(panel.server.as_str())
        .bind(&panel.id)
        .bind(now)
        .bind(panel.revision)
        .execute(&self.0)
        .await?;
        Ok(result.rows_affected() == 1)
    }
}

pub(super) fn payload(panel: &RolePanel, items: &[PanelItem]) -> torero::Result<MessagePayload> {
    let mut card = Card::new().title(&panel.title).text(&panel.body);
    if let Some(picture) = &panel.picture {
        card = card.picture(picture)?;
    }
    if let Some(color) = &panel.color {
        card = card.color(color)?;
    }
    card = card.footer(panel.mode.label());
    let mut payload = MessagePayload::default().without_previews().with_card(card);
    match panel.mode {
        PanelMode::Toggle => {
            for item in items {
                payload = payload.with_button(Button::action(
                    ui::component(&format!(
                        "roles:pub:{}:{}:{}",
                        panel.id, panel.revision, item.role
                    )),
                    item.label.chars().take(45).collect::<String>(),
                )?);
            }
        }
        PanelMode::Select | PanelMode::Exclusive => {
            let choices = items
                .iter()
                .map(|item| {
                    MenuChoice::new(
                        item.role.as_str(),
                        item.label.chars().take(45).collect::<String>(),
                    )
                })
                .collect::<torero::Result<Vec<_>>>()?;
            payload = payload.with_menu(Menu::new(
                ui::component(&format!("roles:pub:{}:{}", panel.id, panel.revision)),
                Some(panel.mode.label().into()),
                choices,
            )?);
        }
    }
    Ok(payload)
}

pub(super) fn assignable(
    scope: &Scope,
    server: &ServerSnapshot,
    bot: &MatadorId,
    role: &MatadorId,
) -> bool {
    let Some(held) = server.member_roles(bot) else {
        return false;
    };
    let Some(position) = server.role_position(role).filter(|pos| *pos > 0) else {
        return false;
    };
    let Some(name) = server.role_name(role) else {
        return false;
    };
    role.as_str() != scope.server.as_str()
        && !matches!(name.to_lowercase().as_str(), "everyone" | "@everyone")
        && held
            .iter()
            .filter_map(|r| server.role_position(r))
            .max()
            .is_some_and(|highest| highest > position)
        && server
            .listed_role_bits(bot)
            .is_some_and(|p| p.contains(Mask::MANAGE_ROLES) || p.contains(Mask::ADMINISTRATOR))
}

pub(super) async fn operationally_reserved(
    pool: &AnyPool,
    server: &ServerId,
    role: &MatadorId,
) -> Result<bool> {
    if crate::app::guard::reserved(pool, server, role).await?
        || crate::app::tickets::staff_role_reserved(pool, server, role).await?
        || crate::app::guard::protected_role(pool, server, role).await?
    {
        return Ok(true);
    }
    Ok(Policy::load(pool, server)
        .await?
        .rules
        .iter()
        .any(|rule| rule.automatic && rule.role == *role))
}

#[derive(Clone, Debug)]
struct PlannedWrite {
    sequence: i64,
    role: MatadorId,
    label: String,
    add: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct WriteResult {
    pub label: String,
    pub add: bool,
    pub outcome: &'static str,
}

/// Reserve one audit row per write in a single transaction, then perform the
/// independent Matador writes concurrently. Every uncertain write remains
/// visible as unknown and is never retried by the bot.
async fn apply_writes(
    roles: &Roles,
    scope: &Scope,
    writes: Vec<(PanelItem, bool)>,
) -> Result<Vec<WriteResult>> {
    if writes.is_empty() {
        return Ok(Vec::new());
    }
    sqlx::query(
        "INSERT INTO role_settings(server_id,rules,revision) VALUES ($1,'[]',1)
         ON CONFLICT(server_id) DO NOTHING",
    )
    .bind(scope.server.as_str())
    .execute(&roles.pool)
    .await?;
    let mut tx = roles.pool.begin().await?;
    let count = writes.len() as i64;
    let last = sqlx::query_scalar::<_, i64>(
        "UPDATE role_settings SET last_event=last_event+$2 WHERE server_id=$1 RETURNING last_event",
    )
    .bind(scope.server.as_str())
    .bind(count)
    .fetch_one(&mut *tx)
    .await?;
    let first = last - count + 1;
    let now = session::now();
    let mut planned = Vec::new();
    for (index, (item, add)) in writes.into_iter().enumerate() {
        let sequence = first + index as i64;
        sqlx::query(
            "INSERT INTO role_events(server_id,sequence,person,label,action,outcome,happened)
             VALUES ($1,$2,$3,$4,$5,'unknown',$6)",
        )
        .bind(scope.server.as_str())
        .bind(sequence)
        .bind(scope.person.as_str())
        .bind(&item.label)
        .bind(if add { "add" } else { "leave" })
        .bind(now)
        .execute(&mut *tx)
        .await?;
        planned.push(PlannedWrite {
            sequence,
            role: item.role,
            label: item.label,
            add,
        });
    }
    sqlx::query("DELETE FROM role_events WHERE server_id=$1 AND sequence<=$2")
        .bind(scope.server.as_str())
        .bind(last - 80)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;

    let client = roles.client.clone();
    let server = scope.server.clone();
    let person = scope.person.clone();
    let calls = planned.iter().map(|write| {
        let client = client.clone();
        let server = server.clone();
        let person = person.clone();
        let role = write.role.clone();
        let add = write.add;
        async move {
            let server_client = client.server(&server);
            let member = server_client.member(person);
            let call = async {
                if add {
                    member.grant_role(&role).await
                } else {
                    member.revoke_role(&role).await
                }
            };
            match timeout(Duration::from_secs(2), call).await {
                Ok(Ok(())) => "ok",
                Ok(Err(torero::Error::MatadorApi { status: 403, .. })) => "refused",
                Ok(Err(torero::Error::MatadorApi { status: 404, .. })) => "blocked",
                _ => "unknown",
            }
        }
    });
    let outcomes = join_all(calls).await;
    let mut results = Vec::new();
    let mut tx = roles.pool.begin().await?;
    for (write, outcome) in planned.into_iter().zip(outcomes) {
        sqlx::query("UPDATE role_events SET outcome=$1 WHERE server_id=$2 AND sequence=$3")
            .bind(outcome)
            .bind(scope.server.as_str())
            .bind(write.sequence)
            .execute(&mut *tx)
            .await?;
        if outcome == "ok" {
            roles.settings.logbook.send(
                &scope.server,
                if write.add { Event::Add } else { Event::Remove },
                Some(&scope.person),
                Some(&write.role),
                "panel",
            );
        }
        results.push(WriteResult {
            label: write.label,
            add: write.add,
            outcome,
        });
    }
    tx.commit().await?;
    Ok(results)
}

fn write_reply(results: &[WriteResult]) -> Reply {
    if results.is_empty() {
        return ui::note(
            tr("Already up to date", "Già aggiornato"),
            tr(
                "Your roles already match that selection.",
                "I tuoi ruoli corrispondono già alla selezione.",
            ),
        );
    }
    let mut card = Card::new().title(tr("Role update", "Aggiornamento ruoli"));
    for result in results {
        let action = if result.add {
            tr("Added", "Aggiunto")
        } else {
            tr("Removed", "Rimosso")
        };
        let outcome = match result.outcome {
            "ok" => tr("Confirmed", "Confermato"),
            "refused" => tr("Refused by Matador", "Rifiutato da Matador"),
            "blocked" => tr("No longer available", "Non più disponibile"),
            _ => tr(
                "Not confirmed: check before retrying",
                "Non confermato: controlla prima di riprovare",
            ),
        };
        card = card.field(
            format!("{action} · {}", session::display(&result.label)),
            outcome,
        );
    }
    if results.iter().any(|r| r.outcome != "ok") {
        card = card.footer(tr(
            "No uncertain write is repeated automatically. Ask staff if Matador does not match this result.",
            "Nessuna scrittura incerta viene ripetuta automaticamente. Chiedi allo staff se Matador non corrisponde a questo esito.",
        ));
    }
    ui::private(card)
}

pub(super) fn selection_writes(
    mode: PanelMode,
    items: &[PanelItem],
    held: &HashSet<MatadorId>,
    values: &[String],
    toggle_role: Option<&MatadorId>,
) -> Option<Vec<(PanelItem, bool)>> {
    let mut writes = Vec::new();
    match mode {
        PanelMode::Toggle => {
            let role = toggle_role?;
            let item = items.iter().find(|item| &item.role == role)?.clone();
            writes.push((item, !held.contains(role)));
        }
        PanelMode::Select => {
            let selected = values
                .iter()
                .map(|value| MatadorId::parse(value).ok())
                .collect::<Option<HashSet<_>>>()?;
            if selected.len() != values.len()
                || selected
                    .iter()
                    .any(|role| !items.iter().any(|item| &item.role == role))
            {
                return None;
            }
            for item in items {
                let want = selected.contains(&item.role);
                let have = held.contains(&item.role);
                if want != have {
                    writes.push((item.clone(), want));
                }
            }
        }
        PanelMode::Exclusive => {
            let [choice] = values else {
                return None;
            };
            let selected = MatadorId::parse(choice).ok()?;
            let target = items.iter().find(|item| item.role == selected)?.clone();
            for item in items {
                if item.role == selected {
                    if !held.contains(&item.role) {
                        writes.push((item.clone(), true));
                    }
                } else if held.contains(&item.role) {
                    writes.push((item.clone(), false));
                }
            }
            if writes.is_empty() && !held.contains(&target.role) {
                writes.push((target, true));
            }
        }
    }
    Some(writes)
}

impl Roles {
    async fn panel_configuration_valid(
        &self,
        scope: &Scope,
        server: &ServerSnapshot,
        items: &[PanelItem],
    ) -> Result<bool> {
        let Some(bot) = self.settings.admins.directory.bot_id() else {
            return Ok(false);
        };
        for item in items {
            if !assignable(scope, server, &bot, &item.role)
                || RoleRisk::inspect(server, &item.role).as_ref() != Some(&item.risk)
                || operationally_reserved(&self.pool, &scope.server, &item.role).await?
            {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Public self-service clicks. These intentionally run before the owner
    /// management branches: the member only needs a live panel in this server
    /// and channel, never setup authority.
    pub(super) async fn public_click(
        &self,
        ctx: &Context,
        scope: &Scope,
        args: &[&str],
    ) -> Result<Reply> {
        let (panel_id, revision, toggle_role) = match args {
            ["pub", panel, revision, role] => {
                let Ok(role) = MatadorId::parse(role) else {
                    return Ok(session::stale());
                };
                ((*panel).to_owned(), (*revision).to_owned(), Some(role))
            }
            ["pub", panel, revision] if ctx.kind() == Some(InteractionKind::Menu) => {
                ((*panel).to_owned(), (*revision).to_owned(), None)
            }
            _ => return Ok(session::stale()),
        };
        let Ok(revision) = revision.parse::<i64>() else {
            return Ok(session::stale());
        };
        let store = PanelStore(self.pool.clone());
        let Some((panel, items)) = store.get(&scope.server, &panel_id).await? else {
            return Ok(session::stale());
        };
        if panel.state != PanelState::Active
            || panel.revision != revision
            || panel.channel != scope.channel
            || items.is_empty()
        {
            return Ok(ui::note(
                tr("Panel unavailable", "Pannello non disponibile"),
                tr(
                    "This role panel is paused, outdated or no longer valid here.",
                    "Questo pannello ruoli è in pausa, obsoleto o non più valido qui.",
                ),
            ));
        }
        let Some(server) = self.settings.admins.directory.server(&scope.server) else {
            return Ok(session::stale());
        };
        let Some(held_list) = server.member_roles(&scope.person) else {
            return Ok(session::stale());
        };
        if server.member_is_bot(&scope.person) != Some(false)
            || !self
                .panel_configuration_valid(scope, &server, &items)
                .await?
        {
            return Ok(ui::note(
                tr("Panel needs review", "Pannello da verificare"),
                tr(
                    "A role, permission or operational reservation changed. Ask the server owner to review the panel.",
                    "Un ruolo, un permesso o una riserva operativa è cambiato. Chiedi al proprietario di verificare il pannello.",
                ),
            ));
        }
        let held = held_list.iter().cloned().collect::<HashSet<_>>();
        let writes = selection_writes(
            panel.mode,
            &items,
            &held,
            ctx.values(),
            toggle_role.as_ref(),
        );
        let Some(writes) = writes else {
            return Ok(session::stale());
        };
        if writes.iter().any(|(_, add)| *add)
            && crate::app::guard::frozen(&self.pool, &scope.server).await?
        {
            return Ok(ui::note(
                tr("Roles temporarily paused", "Ruoli temporaneamente sospesi"),
                tr(
                    "Server protection is active. Try again after it is lifted.",
                    "La protezione del server è attiva. Riprova quando sarà rimossa.",
                ),
            ));
        }
        let results = apply_writes(self, scope, writes).await?;
        Ok(write_reply(&results))
    }
}
