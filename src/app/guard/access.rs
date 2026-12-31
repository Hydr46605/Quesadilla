use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use torero::commands::PermissionMask as Mask;
use torero::components::{Card, Menu, MenuChoice};

use super::*;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Power {
    Setup,
    Log,
    Raid,
    Lock,
    Add,
    Remove,
    Kick,
    Ban,
    Unban,
}

impl Power {
    const ALL: [Self; 9] = [
        Self::Setup,
        Self::Log,
        Self::Raid,
        Self::Lock,
        Self::Add,
        Self::Remove,
        Self::Kick,
        Self::Ban,
        Self::Unban,
    ];

    pub(super) fn key(self) -> &'static str {
        match self {
            Self::Setup => "setup",
            Self::Log => "log",
            Self::Raid => "raid",
            Self::Lock => "lockdown",
            Self::Add => "add",
            Self::Remove => "remove",
            Self::Kick => "kick",
            Self::Ban => "ban",
            Self::Unban => "unban",
        }
    }

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Setup => tr("Setup", "Configurazione"),
            Self::Log => tr("Security log", "Registro sicurezza"),
            Self::Raid => "Anti-raid",
            Self::Lock => "Lockdown",
            Self::Add => tr("Add role", "Aggiungi ruolo"),
            Self::Remove => tr("Remove role", "Rimuovi ruolo"),
            Self::Kick => tr("Mass kick", "Espulsioni di gruppo"),
            Self::Ban => tr("Mass ban", "Ban di gruppo"),
            Self::Unban => tr("Mass unban", "Revoca ban di gruppo"),
        }
    }

    pub(super) fn mask(self) -> Mask {
        match self {
            Self::Setup | Self::Raid => Mask::MANAGE_SERVER,
            Self::Log => Mask::VIEW_AUDIT_LOG,
            Self::Lock => Mask::MANAGE_ROLES | Mask::MANAGE_SERVER,
            Self::Add | Self::Remove => Mask::MANAGE_ROLES,
            Self::Kick => Mask::KICK_MEMBERS,
            Self::Ban | Self::Unban => Mask::BAN_MEMBERS,
        }
    }

    fn requirement(self) -> String {
        match self {
            Self::Setup | Self::Raid => tr("Manage server", "Gestione server").into(),
            Self::Log => tr("View audit log", "Visualizza registro audit").into(),
            Self::Lock => format!(
                "{} + {}",
                tr("Manage server", "Gestione server"),
                tr("Manage roles", "Gestione ruoli")
            ),
            Self::Add | Self::Remove => tr("Manage roles", "Gestione ruoli").into(),
            Self::Kick => tr("Kick", "Espulsioni").into(),
            Self::Ban | Self::Unban => tr("Ban", "Ban").into(),
        }
    }

    fn native(self, bits: Mask) -> bool {
        bits.contains(Mask::ADMINISTRATOR) || bits.contains(self.mask())
    }
}

type Edges = BTreeMap<String, BTreeSet<Power>>;

#[derive(Default)]
pub(super) struct Graph {
    owner: Option<String>,
    pub(super) revision: i64,
    edges: Edges,
}

impl Graph {
    pub(super) async fn load(pool: &AnyPool, id: &ServerId) -> Result<Self> {
        let row = sqlx::query_as::<_, (String, i64, String)>(
            "SELECT owner_id,revision,grants_json FROM guard_graphs WHERE server_id=$1",
        )
        .bind(id.as_str())
        .fetch_optional(pool)
        .await?;
        let Some((owner, revision, body)) = row else {
            return Ok(Self::default());
        };
        let edges = serde_json::from_str(&body)
            .map_err(|_| sqlx::Error::Protocol("invalid role graph".into()))?;
        Ok(Self {
            owner: Some(owner),
            revision,
            edges,
        })
    }

    pub(super) fn protected(&self, id: &MatadorId) -> bool {
        self.edges.contains_key(id.as_str())
    }

    fn current(&self, server: &ServerSnapshot) -> bool {
        self.owner
            .as_deref()
            .is_some_and(|id| server.owner_id().is_some_and(|owner| owner.as_str() == id))
    }

    pub(super) fn allows(
        &self,
        settings: &ServerSettings,
        ids: &InteractionContextIds,
        power: Power,
    ) -> bool {
        let (Some(server_id), Some(actor), Some(channel), Some(mask)) = (
            &ids.server_id,
            &ids.person_id,
            &ids.channel_id,
            ids.permissions,
        ) else {
            return false;
        };
        let Some(server) = settings.admins.directory.server(server_id) else {
            return false;
        };
        power.native(mask)
            && self.current(&server)
            && server.text_channels().contains_key(channel)
            && server.member_is_bot(actor) == Some(false)
            && server.member_roles(actor).is_some_and(|roles| {
                roles.iter().any(|role| {
                    self.edges
                        .get(role.as_str())
                        .is_some_and(|set| set.contains(&power))
                        && eligible(&server, server_id, role, power)
                })
            })
    }

    pub(super) fn any(&self, settings: &ServerSettings, ids: &InteractionContextIds) -> bool {
        Power::ALL
            .into_iter()
            .any(|p| self.allows(settings, ids, p))
    }
}

fn eligible(server: &ServerSnapshot, id: &ServerId, role: &MatadorId, power: Power) -> bool {
    id.as_str() != role.as_str()
        && server.role_position(role).is_some_and(|p| p > 0)
        && server
            .role_name(role)
            .is_some_and(|s| !matches!(s.to_lowercase().as_str(), "everyone" | "@everyone"))
        && server
            .roles()
            .and_then(|r| r.get(role))
            .copied()
            .flatten()
            .is_some_and(|bits| power.native(bits))
}

pub(super) struct Edit {
    revision: i64,
    role: MatadorId,
    name: String,
    power: Power,
    grant: bool,
}

fn graph_view(graph: &Graph, server: &ServerSnapshot, page: usize) -> Reply {
    let mut card = Card::new()
        .title(tr("Role → action", "Ruolo → azione"))
        .text(tr(
            "Use /access role: to edit. Each action also requires its Matador permission.",
            "Usa /access role: per modificare. Ogni azione richiede anche il permesso Matador.",
        ));
    for (role, powers) in graph.edges.iter().skip(page * 6).take(6) {
        let Ok(role) = MatadorId::parse(role) else {
            continue;
        };
        let leaves = powers
            .iter()
            .map(|p| format!("↳ {}", p.label()))
            .collect::<Vec<_>>();
        card = card.field(role_name(server, &role), leaves.join("\n"));
    }
    let mut reply = ui::private(card);
    if page > 0 {
        reply = reply.with_button(ui::button(
            &format!("access:page:{}", page - 1),
            tr("Back", "Indietro"),
        ))
    }
    if graph.edges.len() > (page + 1) * 6 {
        reply = reply.with_button(ui::button(
            &format!("access:page:{}", page + 1),
            tr("Next", "Avanti"),
        ))
    }
    reply.with_button(ui::button("guard", tr("Security", "Sicurezza")))
}

impl Guard {
    pub(super) async fn access(&self, ctx: &Context, scope: &Scope, arg: &str) -> Result<Reply> {
        if !self.owner(ctx, scope) {
            return Ok(session::denied());
        }
        let Some(server) = self.snapshot(scope) else {
            return Ok(session::stale());
        };
        let mut graph = Graph::load(&self.pool, &scope.server).await?;
        if !graph.current(&server) {
            graph.edges.clear();
        }
        let role = if ctx.kind() == Some(InteractionKind::Menu) {
            let Some((role, rev)) = arg.split_once(':') else {
                return Ok(session::stale());
            };
            if rev.parse() != Ok(graph.revision) {
                return Ok(session::stale());
            }
            MatadorId::parse(role).ok()
        } else if let Some(page) = arg.strip_prefix("page:") {
            return Ok(graph_view(
                &graph,
                &server,
                page.parse::<usize>().unwrap_or(0).min(42),
            ));
        } else if ctx.event().options.is_empty() {
            return Ok(graph_view(&graph, &server, 0));
        } else {
            ctx.matador_id_option("role").ok().flatten()
        };
        let Some(role) = role else {
            return Ok(session::stale());
        };
        let powers = graph.edges.get(role.as_str());
        let label = role_name(&server, &role);
        if ctx.kind() == Some(InteractionKind::Menu) {
            let [key] = ctx.values() else {
                return Ok(session::stale());
            };
            let Some(power) = Power::ALL.into_iter().find(|p| p.key() == key) else {
                return Ok(session::stale());
            };
            let grant = !powers.is_some_and(|s| s.contains(&power));
            if grant && !eligible(&server, &scope.server, &role, power) {
                return Ok(session::denied());
            }
            let title = if grant {
                tr("Grant access", "Concedi accesso")
            } else {
                tr("Revoke access", "Revoca accesso")
            };
            let reply = ui::note(
                title,
                &format!(
                    "{label} → {}\nMatador: {}",
                    power.label(),
                    power.requirement()
                ),
            );
            let edit = Edit {
                role,
                name: label,
                power,
                grant,
                revision: graph.revision,
            };
            return Ok(self.review(ctx, scope, Review::Edit(edit), reply).await);
        }
        let mut choices = Vec::new();
        let mut lines = Vec::new();
        for p in Power::ALL {
            let enabled = powers.is_some_and(|s| s.contains(&p));
            let available = eligible(&server, &scope.server, &role, p);
            let mark = match (available, enabled) {
                (false, _) => "×",
                (_, true) => "✓",
                _ => "–",
            };
            lines.push(format!("{mark} {} · {}", p.label(), p.requirement()));
            if enabled || available {
                choices.push(
                    MenuChoice::new(
                        p.key(),
                        format!("{} {}", if enabled { "−" } else { "+" }, p.label()),
                    )
                    .expect("power"),
                );
            }
        }
        let card = Card::new().title(label).text(lines.join("\n")).footer(tr(
            "✓ Granted · – Off · × Missing native permission",
            "✓ Concesso · – Spento · × Manca il permesso nativo",
        ));
        let mut reply = ui::private(card)
            .with_button(ui::button("access", tr("Role → action", "Ruolo → azione")));
        if !choices.is_empty() {
            let id = ui::component(&format!("access:{role}:{}", graph.revision));
            reply = reply.with_menu(
                Menu::new(
                    id,
                    Some(tr("Change access", "Modifica accesso").into()),
                    choices,
                )
                .expect("power menu"),
            );
        }
        Ok(reply)
    }

    pub(super) async fn save_access(
        &self,
        ctx: &Context,
        scope: &Scope,
        edit: Edit,
    ) -> Result<Reply> {
        let mut graph = Graph::load(&self.pool, &scope.server).await?;
        let Some(server) = self.snapshot(scope) else {
            return Ok(session::stale());
        };
        if !self.owner(ctx, scope)
            || edit.revision != graph.revision
            || role_name(&server, &edit.role) != edit.name
        {
            return Ok(session::stale());
        }
        if !graph.current(&server) {
            graph.edges.clear()
        }
        let role = edit.role.as_str();
        if edit.grant {
            if !eligible(&server, &scope.server, &edit.role, edit.power)
                || graph.edges.len() >= 250 && !graph.protected(&edit.role)
            {
                return Ok(session::denied());
            }
            graph
                .edges
                .entry(role.into())
                .or_default()
                .insert(edit.power);
        } else if let Some(set) = graph.edges.get_mut(role) {
            set.remove(&edit.power);
            if set.is_empty() {
                graph.edges.remove(role);
            }
        } else {
            return Ok(session::stale());
        }
        let mut tx = self.pool.begin().await?;
        let changed=sqlx::query("INSERT INTO guard_graphs(server_id,owner_id,revision,grants_json) VALUES($1,$2,1,$3)
            ON CONFLICT(server_id) DO UPDATE SET owner_id=excluded.owner_id,revision=guard_graphs.revision+1,
            grants_json=excluded.grants_json WHERE guard_graphs.revision=$4")
            .bind(scope.server.as_str()).bind(scope.person.as_str()).bind(serde_json::to_string(&graph.edges).expect("typed graph"))
            .bind(edit.revision).execute(&mut *tx).await?;
        if changed.rows_affected() != 1 {
            return Ok(session::stale());
        }
        let op = if edit.grant { "grant" } else { "revoke" };
        audit::record(
            &mut tx,
            scope,
            ctx,
            &format!("{op}.{}", edit.power.key()),
            role,
            "",
        )
        .await?;
        tx.commit().await?;
        self.settings
            .logbook
            .staff(scope, Event::Access, Some(&edit.role), op);
        Ok(graph_view(&graph, &server, 0).update())
    }
}
