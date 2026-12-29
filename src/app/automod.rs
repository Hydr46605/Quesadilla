use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;
use tokio::sync::Mutex;
use tokio::time::timeout;
use torero::client::FilterSettings;
use torero::commands::PermissionMask;
use torero::components::Card;
use torero::{Client, Command, Context, Reply, Result, Router};

use super::language::tr;
use super::session::{self, Pending, Scope};
use super::ui;
use crate::config::ServerSettings;

pub(super) fn command() -> Command {
    Command::chat(
        "automod",
        "Inspect and manage Matador's native server filters",
    )
    .needs(PermissionMask::MANAGE_SERVER)
}

#[derive(Clone, Copy)]
enum Rule {
    Links,
    Invites,
}

impl Rule {
    fn key(self) -> &'static str {
        match self {
            Self::Links => "links",
            Self::Invites => "invites",
        }
    }
    fn label(self) -> &'static str {
        match self {
            Self::Links => tr("Link filter", "Filtro link"),
            Self::Invites => tr("Invite filter", "Filtro inviti"),
        }
    }
    fn read(self, policy: &FilterSettings) -> Option<bool> {
        policy.get(self.key())?.as_bool()
    }
}

fn state(enabled: bool) -> &'static str {
    if enabled {
        tr("On", "Attivo")
    } else {
        tr("Off", "Disattivato")
    }
}

struct Filters {
    client: Client,
    settings: Arc<ServerSettings>,
    pending: Pending<(Rule, bool)>,
    writing: Mutex<()>,
}

pub(super) fn register(
    router: &mut Router,
    settings: Arc<ServerSettings>,
    client: Client,
) -> Result<()> {
    let lang = settings.languages.clone();
    let service = Arc::new(Filters {
        client,
        settings,
        pending: Pending::new(),
        writing: Mutex::new(()),
    });
    let handler = lang.wrap(move |ctx: Context| {
        let service = service.clone();
        async move {
            let reply = match timeout(Duration::from_millis(2700), service.handle(&ctx)).await {
                Ok(Ok(reply)) => reply,
                _ => session::uncertain(),
            };
            Ok(if ctx.is_command() {
                reply
            } else {
                reply.update()
            })
        }
    });
    router.command(command(), handler.clone())?;
    router.button("filters", handler)?;
    Ok(())
}

impl Filters {
    async fn handle(&self, ctx: &Context) -> Result<Reply> {
        let Some(scope) = Scope::current(ctx, &self.settings) else {
            return Ok(session::denied());
        };
        if !self.settings.admins.permits(ctx.ids())
            || !ctx.ids().permissions.is_some_and(|p| {
                p.contains(PermissionMask::ADMINISTRATOR)
                    || p.contains(PermissionMask::MANAGE_SERVER)
            })
        {
            return Ok(ui::note(
                "AutoMod",
                tr(
                    "I need to verify your Manage server permission.",
                    "Devo poter verificare il tuo permesso di gestire il server.",
                ),
            ));
        }
        let server = self.client.server(&scope.server);
        let arg = ctx.component_argument().unwrap_or_default();
        if let Some((action, id)) = arg.split_once(':') {
            let Some((rule, was)) = self.pending.take(&scope, id).await else {
                return Ok(session::stale());
            };
            if action == "cancel" {
                return Ok(ui::note("AutoMod", tr("No changes.", "Nessuna modifica."))
                    .with_button(ui::button("filters", tr("Back", "Indietro"))));
            }
            if action != "apply" {
                return Ok(session::stale());
            }
            let Ok(_guard) = self.writing.try_lock() else {
                return Ok(session::stale());
            };
            // Matador accepts a full replacement, so merge only the reviewed bit into a fresh policy.
            let mut current = server.filter_settings().await?;
            if rule.read(&current) != Some(was) {
                return Ok(session::stale());
            }
            current.replace(rule.key(), Value::Bool(!was))?;
            server.replace_filters(&current).await?;
            let updated = server.filter_settings().await?;
            if rule.read(&updated) != Some(!was) {
                return Ok(session::uncertain());
            }
            return Ok(overview(&updated, Some(rule)));
        }
        let Ok(policy) = server.filter_settings().await else {
            return Ok(ui::note(
                "AutoMod",
                tr(
                    "Matador didn't return a filter policy. Check my server permissions.",
                    "Matador non ha restituito i filtri. Controlla i miei permessi sul server.",
                ),
            )
            .with_button(ui::button("filters", tr("Retry", "Riprova"))));
        };
        if arg.is_empty() {
            return Ok(overview(&policy, None));
        }
        let Some(rule) = [Rule::Links, Rule::Invites]
            .into_iter()
            .find(|r| r.key() == arg)
        else {
            return Ok(session::stale());
        };
        let Some(was) = rule.read(&policy) else {
            return Ok(session::stale());
        };
        if !self.pending.offer(&scope, ctx, (rule, was)).await {
            return Ok(session::stale());
        }
        let id = ctx.interaction_id();
        Ok(ui::private(Card::new().title(rule.label())
            .text(tr("Applies to this entire server. Matador handles enforcement and existing exemptions.","La modifica vale per tutto il server. Matador applica la regola e mantiene le eccezioni."))
            .field(tr("Now","Adesso"),state(was)).field(tr("After confirmation","Dopo la conferma"),state(!was)))
            .with_button(ui::button(&format!("filters:apply:{id}"),if was{tr("Disable","Disattiva")}else{tr("Enable","Attiva")}))
            .with_button(ui::button(&format!("filters:cancel:{id}"),tr("Cancel","Annulla"))))
    }
}

fn overview(policy: &FilterSettings, saved: Option<Rule>) -> Reply {
    let mut card=Card::new().title("AutoMod").text(match saved{
        Some(rule)=>format!("{}: {}",rule.label(),tr("change verified","modifica verificata")),
        None=>tr("Matador filters messages directly. Select a filter to review a change.","Matador filtra direttamente i messaggi. Seleziona un filtro per rivedere la modifica prima di applicarla.").into()
    });
    let mut buttons = Vec::new();
    for rule in [Rule::Links, Rule::Invites] {
        let label = if let Some(enabled) = rule.read(policy) {
            buttons.push(ui::button(&format!("filters:{}", rule.key()), rule.label()));
            state(enabled)
        } else {
            tr("Not editable here", "Non modificabile qui")
        };
        card = card.field(rule.label(), label);
    }
    if let Some(words) = policy.get("words").and_then(Value::as_array) {
        card = card.field(tr("Word rules", "Parole filtrate"), words.len().to_string());
    }
    if let Some(limit) = policy.get("mentions").and_then(Value::as_u64) {
        card = card.field(tr("Mentions", "Menzioni"), limit.to_string());
    }
    let mut reply = ui::private(card);
    for button in buttons {
        reply = reply.with_button(button);
    }
    reply.with_button(ui::button("moderate", tr("Moderation", "Moderazione")))
}
