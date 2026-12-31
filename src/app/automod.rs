use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;
use tokio::sync::Mutex;
use tokio::time::timeout;
use torero::client::FilterSettings;
use torero::commands::PermissionMask;
use torero::components::{Card, Form, FormField};
use torero::events::InteractionKind;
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
    Words,
    Mentions,
}

impl Rule {
    fn key(self) -> &'static str {
        match self {
            Self::Links => "links",
            Self::Invites => "invites",
            Self::Words => "words",
            Self::Mentions => "mentions",
        }
    }
    fn label(self) -> &'static str {
        match self {
            Self::Links => tr("Link filter", "Filtro link"),
            Self::Invites => tr("Invite filter", "Filtro inviti"),
            Self::Words => tr("Word filter", "Filtro parole"),
            Self::Mentions => tr("Mention limit", "Limite menzioni"),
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
    pending: Pending<Change>,
    writing: Mutex<()>,
}

enum Change {
    Form(&'static str),
    Review {
        rule: Rule,
        before: Value,
        after: Value,
    },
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
            if matches!(ctx.name(), Some("filters" | "automod")) {
                return Ok(service.settings.navigation.show(&ctx, reply));
            }
            Ok(
                if ctx.is_command()
                    || ctx.kind() == Some(InteractionKind::Form)
                    || !reply.is_private()
                {
                    reply
                } else {
                    reply.update()
                },
            )
        }
    });
    router.command(command(), handler.clone())?;
    router.form("filters", handler.clone())?;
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
        if ctx.kind() == Some(InteractionKind::Form) {
            let Some(id) = arg.strip_prefix("input:") else {
                return Ok(session::stale());
            };
            let Some(Change::Form(action)) = self.pending.take(&scope, id).await else {
                return Ok(session::stale());
            };
            let policy = server.filter_settings().await?;
            return Ok(self.review_input(ctx, &scope, &policy, action).await);
        }
        if let Some(action) = ["add", "remove", "limit"].into_iter().find(|a| *a == arg) {
            if !self.pending.offer(&scope, ctx, Change::Form(action)).await {
                return Ok(session::stale());
            }
            let (title, label) = match action {
                "limit" => (
                    tr("Mention limit", "Limite menzioni"),
                    tr("Number from 1 to 100", "Numero da 1 a 100"),
                ),
                "add" => (
                    tr("Block a word", "Blocca una parola"),
                    tr("Word or phrase (1–60)", "Parola o frase (1–60)"),
                ),
                _ => (
                    tr("Remove a word", "Rimuovi una parola"),
                    tr("Exact word or phrase", "Parola o frase esatta"),
                ),
            };
            let field = FormField::new(ui::component("value"), label, false)?;
            let id = ui::component(&format!("filters:input:{}", ctx.interaction_id()));
            return Ok(Reply::default().with_form(Form::new(id, title, vec![field])?));
        }
        if let Some((action, id)) = arg.split_once(':') {
            let Some(Change::Review {
                rule,
                before,
                after,
            }) = self.pending.take(&scope, id).await
            else {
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
            // Matador accepts a full replacement. Merge only the reviewed field.
            let mut current = server.filter_settings().await?;
            if current.get(rule.key()) != Some(&before) {
                return Ok(session::stale());
            }
            current.replace(rule.key(), after.clone())?;
            server.replace_filters(&current).await?;
            let updated = server.filter_settings().await?;
            if updated.get(rule.key()) != Some(&after) {
                return Ok(session::uncertain());
            }
            return Ok(overview(
                &updated,
                Some(rule),
                self.settings.moderation_art.as_deref(),
            ));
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
            return Ok(overview(
                &policy,
                None,
                self.settings.moderation_art.as_deref(),
            ));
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
        let proposed = Change::Review {
            rule,
            before: Value::Bool(was),
            after: Value::Bool(!was),
        };
        if !self.pending.offer(&scope, ctx, proposed).await {
            return Ok(session::stale());
        }
        let id = ctx.interaction_id();
        Ok(ui::private(
            ui::illustrated(
                Card::new().title(rule.label())
                    .text(tr("Applies to this entire server. Matador handles enforcement and existing exemptions.","La modifica vale per tutto il server. Matador applica la regola e mantiene le eccezioni."))
                    .field(tr("Now","Adesso"),state(was)).field(tr("After confirmation","Dopo la conferma"),state(!was)),
                self.settings.moderation_art.as_deref(),
            )
            .expect("validated moderation picture"),
        )
            .with_button(ui::button(&format!("filters:apply:{id}"),if was{tr("Disable","Disattiva")}else{tr("Enable","Attiva")}))
            .with_button(ui::button(&format!("filters:cancel:{id}"),tr("Cancel","Annulla"))))
    }

    async fn review_input(
        &self,
        ctx: &Context,
        scope: &Scope,
        policy: &FilterSettings,
        action: &str,
    ) -> Reply {
        let invalid = || {
            ui::note("AutoMod",tr(
            "Check the value. The filter may already match or use an unsupported format.",
            "Controlla il valore. Il filtro potrebbe essere già aggiornato o avere un formato non supportato."
        )).with_button(ui::button("filters",tr("Back","Indietro")))
        };
        let Some(value) = session::input(ctx, "value", 60).filter(|v| !v.contains('\n')) else {
            return invalid();
        };
        let (rule, before, after, summary) = if action == "limit" {
            let Some(current) = policy.get("mentions").filter(|v| v.is_u64()) else {
                return invalid();
            };
            let Ok(limit @ 1..=100) = value.parse::<u64>() else {
                return invalid();
            };
            if current.as_u64() == Some(limit) {
                return invalid();
            }
            (
                Rule::Mentions,
                current.clone(),
                Value::from(limit),
                format!("{current} → {limit}"),
            )
        } else {
            let Some(words) = editable_words(policy) else {
                return invalid();
            };
            let mut next = words.clone();
            let label = if action == "add" {
                if words.len() >= 256
                    || words.iter().any(|w| {
                        w.as_str()
                            .is_some_and(|s| s.to_lowercase() == value.to_lowercase())
                    })
                {
                    return invalid();
                }
                next.push(Value::from(value));
                tr("Block", "Blocca")
            } else {
                let Some(pos) = words.iter().position(|v| v.as_str() == Some(value)) else {
                    return invalid();
                };
                next.remove(pos);
                tr("Remove", "Rimuovi")
            };
            (
                Rule::Words,
                Value::Array(words.clone()),
                Value::Array(next),
                format!("{label}: {}", session::display(value)),
            )
        };
        if !self
            .pending
            .offer(
                scope,
                ctx,
                Change::Review {
                    rule,
                    before,
                    after,
                },
            )
            .await
        {
            return session::stale();
        }
        let id = ctx.interaction_id();
        ui::private(
            ui::illustrated(
                Card::new().title(rule.label()).text(summary).footer(tr(
                    "Applies to the entire server.",
                    "La modifica vale per tutto il server.",
                )),
                self.settings.moderation_art.as_deref(),
            )
            .expect("validated moderation picture"),
        )
        .with_button(ui::primary(
            &format!("filters:apply:{id}"),
            tr("Apply", "Applica"),
        ))
        .with_button(ui::button(
            &format!("filters:cancel:{id}"),
            tr("Cancel", "Annulla"),
        ))
    }
}

fn editable_words(policy: &FilterSettings) -> Option<&Vec<Value>> {
    policy.get("words")?.as_array().filter(|words| {
        words.len() <= 256
            && words
                .iter()
                .all(|w| w.as_str().is_some_and(|s| s.len() <= 240))
    })
}

fn overview(policy: &FilterSettings, saved: Option<Rule>, picture: Option<&str>) -> Reply {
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
        if editable_words(policy).is_some() {
            if words.len() < 256 {
                buttons.push(ui::button("filters:add", tr("Block word", "Blocca parola")));
            }
            if !words.is_empty() {
                buttons.push(ui::button(
                    "filters:remove",
                    tr("Remove word", "Rimuovi parola"),
                ));
            }
        }
    }
    if let Some(limit) = policy.get("mentions").and_then(Value::as_u64) {
        card = card.field(tr("Mentions", "Menzioni"), limit.to_string());
        buttons.push(ui::button("filters:limit", Rule::Mentions.label()));
    }
    let mut reply =
        ui::private(ui::illustrated(card, picture).expect("validated moderation picture"));
    for button in buttons {
        reply = reply.with_button(button);
    }
    reply.with_button(ui::button("moderate", tr("Moderation", "Moderazione")))
}
