mod discord;
mod model;

use std::sync::Arc;
use std::time::Duration;

use sqlx::{AnyPool, Result};
use tokio::time::{Instant, timeout};
use torero::commands::{CommandOption, PermissionMask as Mask};
use torero::components::{Card, Form, FormField};
use torero::events::{InteractionKind, ServerSnapshot};
use torero::{Client, Command, Context, Reply, Router};

use self::model::{Item, Layout};
use super::language::tr;
use super::session::{self, Pending, Scope};
use super::ui;
use crate::config::ServerSettings;

const BATCH: usize = 5;

pub(super) fn commands() -> [Command; 2] {
    [
        Command::chat(
            "template",
            "Preview a public Discord template before importing its structure",
        )
        .with_option(CommandOption::text("code").about("discord.new link or public template code"))
        .needs(Mask::ADMINISTRATOR),
        Command::chat(
            "backup",
            "Save or restore the visible server layout without messages or members",
        )
        .needs(Mask::ADMINISTRATOR),
    ]
}

enum Review {
    Code,
    Save(Layout),
    Create(Vec<Item>),
}

struct Layouts {
    settings: Arc<ServerSettings>,
    pool: AnyPool,
    client: Client,
    pending: Pending<Review>,
}

pub(super) fn register(
    router: &mut Router,
    settings: Arc<ServerSettings>,
    pool: AnyPool,
    client: Client,
) -> torero::Result<()> {
    let languages = settings.languages.clone();
    let layouts = Arc::new(Layouts {
        settings,
        pool,
        client,
        pending: Pending::new(),
    });
    let handler = languages.wrap(move |ctx: Context| {
        let layouts = layouts.clone();
        async move {
            let Some(scope) = Scope::current(&ctx, &layouts.settings) else {
                return Ok(session::denied());
            };
            let reply =
                match timeout(Duration::from_millis(3300), layouts.handle(&ctx, &scope)).await {
                    Ok(Ok(reply)) => reply,
                    _ => session::uncertain(),
                };
            Ok(reply)
        }
    });
    for command in commands() {
        router.command(command, handler.clone())?;
    }
    router.button("layout", handler.clone())?;
    router.form("layout", handler)?;
    Ok(())
}

fn back(reply: Reply) -> Reply {
    reply.with_button(ui::button(
        "layout",
        tr("Templates & backups", "Modelli e backup"),
    ))
}

fn incomplete() -> Reply {
    back(ui::note(
        tr("Incomplete server data", "Dati incompleti"),
        tr(
            "Wait for Matador to provide the channel and role lists.",
            "Attendi che Matador invii gli elenchi dei canali e dei ruoli.",
        ),
    ))
}

fn encode(layout: &Layout) -> Result<String> {
    serde_json::to_string(layout).map_err(|_| sqlx::Error::Protocol("invalid server layout".into()))
}

fn decode(body: &str) -> Result<Layout> {
    serde_json::from_str(body).map_err(|_| sqlx::Error::Protocol("invalid server layout".into()))
}

impl Layouts {
    fn authorized(&self, ctx: &Context, scope: &Scope) -> Option<Arc<ServerSnapshot>> {
        let server = self.settings.admins.directory.server(&scope.server)?;
        (scope.admin
            && server.owner_id() == Some(&scope.person)
            && server.text_channels().contains_key(&scope.channel)
            && ctx.ids().permissions?.contains(Mask::ADMINISTRATOR))
        .then_some(server)
    }

    async fn handle(&self, ctx: &Context, scope: &Scope) -> Result<Reply> {
        let Some(server) = self.authorized(ctx, scope) else {
            return Ok(ui::note(
                tr("Owner only", "Solo per il proprietario"),
                tr(
                    "The configured owner needs the Administrator permission in this channel.",
                    "Serve il proprietario configurato con il permesso di amministratore nel canale.",
                ),
            ));
        };
        let args = ctx
            .component_argument()
            .unwrap_or_default()
            .split(':')
            .collect::<Vec<_>>();
        let submitted = ctx.kind() == Some(InteractionKind::Form);
        if submitted || ctx.name() == Some("template") || args == ["discord"] {
            if submitted {
                let ["code", nonce] = args.as_slice() else {
                    return Ok(session::stale());
                };
                if !matches!(self.pending.take(scope, nonce).await, Some(Review::Code)) {
                    return Ok(session::stale());
                }
            }
            let Some(code) = ctx.text_option("code") else {
                if submitted || !self.pending.offer(scope, ctx, Review::Code).await {
                    return Ok(session::stale());
                }
                let field = FormField::new(
                    ui::component("code"),
                    tr("discord.new link or code", "Link discord.new o codice"),
                    false,
                )
                .expect("code");
                let form = Form::new(
                    ui::component(&format!("layout:code:{}", ctx.interaction_id())),
                    tr("Discord template", "Modello Discord"),
                    vec![field],
                )
                .expect("template form");
                return Ok(Reply::default().with_form(form));
            };
            let Some(layout) = discord::fetch(code).await else {
                return Ok(back(ui::note(
                    tr("Template unavailable", "Modello non disponibile"),
                    tr(
                        "Use a public discord.new template, not a server invite. No changes made.",
                        "Usa un modello pubblico discord.new, non un invito al server. Nessuna modifica.",
                    ),
                )));
            };
            return self.preview(ctx, scope, layout).await;
        }
        let reply = match args.as_slice() {
            [""] => self
                .settings
                .navigation
                .private_page(ctx, self.home(scope).await?),
            ["save"] => {
                let Some(layout) = Layout::capture(&server, &scope.server) else {
                    return Ok(incomplete());
                };
                let card=Card::new().title(tr("Save layout?","Salvare la struttura?"))
                    .text(tr("Keep the five latest snapshots here. Only names, types and category references. No messages, members or permissions.",
                        "Conservo gli ultimi cinque backup qui. Solo nomi, tipi e categorie. Nessun messaggio, membro o permesso."))
                    .field(tr("Included","Inclusi"),layout.items.len().to_string())
                    .field(tr("Excluded","Esclusi"),layout.skipped.to_string());
                if layout.items.is_empty() {
                    return Ok(back(ui::private(card)));
                }
                self.confirm(
                    ctx,
                    scope,
                    Review::Save(layout),
                    card,
                    tr("Save backup", "Salva backup"),
                )
                .await
            }
            ["restore", key] => {
                let Some(body) = sqlx::query_scalar::<_, String>(
                    "SELECT layout FROM server_backups WHERE server_id=$1 AND snapshot_id=$2",
                )
                .bind(scope.server.as_str())
                .bind(*key)
                .fetch_optional(&self.pool)
                .await?
                else {
                    return Ok(session::stale());
                };
                self.preview(ctx, scope, decode(&body)?).await?
            }
            ["cancel", nonce] => {
                self.pending.take(scope, nonce).await;
                self.home(scope).await?
            }
            ["apply", nonce] => match self.pending.take(scope, nonce).await {
                Some(Review::Save(layout))
                    if Layout::capture(&server, &scope.server).as_ref() == Some(&layout) =>
                {
                    self.save(scope, ctx, &layout).await?;
                    self.home(scope)
                        .await?
                        .with_card(Card::new().title(tr("Backup saved", "Backup salvato")))
                }
                Some(Review::Create(items)) => self.create(ctx, scope, items).await?,
                _ => session::stale(),
            },
            ["omit", nonce, index] => {
                let Ok(index) = index.parse::<usize>() else {
                    return Ok(session::stale());
                };
                let Some(Review::Create(mut items)) = self.pending.take(scope, nonce).await else {
                    return Ok(session::stale());
                };
                if index >= items.len().min(BATCH) {
                    return Ok(session::stale());
                }
                let removed = items.remove(index);
                let note = format!(
                    "{}: {}",
                    tr("Excluded", "Escluso"),
                    session::display(&removed.name)
                );
                self.batch(ctx, scope, items, note).await
            }
            ["skip", nonce] => match self.pending.take(scope, nonce).await {
                Some(Review::Create(items)) => {
                    self.batch(
                        ctx,
                        scope,
                        items.into_iter().skip(BATCH).collect(),
                        String::new(),
                    )
                    .await
                }
                _ => session::stale(),
            },
            _ => session::stale(),
        };
        Ok(reply)
    }

    async fn home(&self, scope: &Scope) -> Result<Reply> {
        let mut reply=ui::scene(tr("Templates & backups","Modelli e backup"),tr(
            "Save this server's structure or import a public Discord template. Review each batch first. Existing roles and channels stay in place.",
            "Salva la struttura del server o importa un modello pubblico di Discord. Prima di creare ruoli e canali vedrai l'anteprima. Quelli esistenti non cambiano."), self.settings.backup_art.as_deref())
            .with_button(ui::primary("layout:save",tr("New backup","Nuovo backup")))
            .with_button(ui::button("layout:discord",tr("Import Discord","Importa da Discord")));
        let rows=sqlx::query_as::<_,(String,i64,String)>("SELECT snapshot_id,created,layout FROM server_backups
            WHERE server_id=$1 ORDER BY created DESC,length(snapshot_id) DESC,snapshot_id DESC LIMIT 5")
            .bind(scope.server.as_str()).fetch_all(&self.pool).await?;
        let mut card = Card::new().title(tr(
            "Restore missing items",
            "Ripristina gli elementi mancanti",
        ));
        if rows.is_empty() {
            card = card.text(tr(
                "No backups for this server yet.",
                "Nessun backup per questo server.",
            ))
        }
        for (i, (key, when, body)) in rows.iter().enumerate() {
            let label = format!("{} {}", tr("Backup", "Backup"), i + 1);
            let count = decode(body)?.items.len();
            card = card.field(
                &label,
                format!(
                    "{} · {count} {}",
                    session::age(*when),
                    tr("items", "elementi")
                ),
            );
            reply = reply.with_button(ui::button(&format!("layout:restore:{key}"), &label));
        }
        Ok(reply
            .with_card(card)
            .with_button(ui::button("open-setup", tr("Setup", "Configurazione"))))
    }

    async fn save(&self, scope: &Scope, ctx: &Context, layout: &Layout) -> Result<()> {
        let mut tx = self.pool.begin().await?;
        let id = scope.server.as_str();
        sqlx::query(
            "INSERT INTO server_backups(server_id,snapshot_id,created,layout) VALUES ($1,$2,$3,$4)",
        )
        .bind(id)
        .bind(ctx.interaction_id().as_str())
        .bind(session::now())
        .bind(encode(layout)?)
        .execute(&mut *tx)
        .await?;
        sqlx::query("DELETE FROM server_backups WHERE server_id=$1 AND snapshot_id NOT IN
            (SELECT snapshot_id FROM server_backups WHERE server_id=$1 ORDER BY created DESC,length(snapshot_id) DESC,snapshot_id DESC LIMIT 5)")
            .bind(id).execute(&mut *tx).await?;
        tx.commit().await
    }

    async fn confirm(
        &self,
        ctx: &Context,
        scope: &Scope,
        review: Review,
        card: Card,
        label: &str,
    ) -> Reply {
        if !self.pending.offer(scope, ctx, review).await {
            return session::stale();
        }
        let id = ctx.interaction_id();
        ui::private(card)
            .with_button(ui::primary(&format!("layout:apply:{id}"), label))
            .with_button(ui::button(
                &format!("layout:cancel:{id}"),
                tr("Cancel", "Annulla"),
            ))
    }

    async fn preview(&self, ctx: &Context, scope: &Scope, mut layout: Layout) -> Result<Reply> {
        let Some(server) = self.authorized(ctx, scope) else {
            return Ok(session::denied());
        };
        let Some(mut seen) = model::existing(&server) else {
            return Ok(incomplete());
        };
        let total = layout.items.len();
        let receipts = sqlx::query_as::<_, (String, Option<String>)>(
            "SELECT resource,created_id FROM layout_creations WHERE server_id=$1",
        )
        .bind(scope.server.as_str())
        .fetch_all(&self.pool)
        .await?;
        for (key, id) in receipts {
            if seen.contains(&key)
                && let Some(id) = id
            {
                sqlx::query("DELETE FROM layout_creations WHERE server_id=$1 AND resource=$2 AND created_id=$3")
                    .bind(scope.server.as_str()).bind(&key).bind(id).execute(&self.pool).await?;
            }
            seen.insert(key);
        }
        layout.items.retain(|item| seen.insert(item.key()));
        let note = format!(
            "{}: {} · {}: {}",
            tr("Existing or pending", "Presenti o in sospeso"),
            total - layout.items.len(),
            tr(
                "Restricted, duplicate or unsupported",
                "Riservati, duplicati o non supportati"
            ),
            layout.skipped
        );
        Ok(self.batch(ctx, scope, layout.items, note).await)
    }

    async fn batch(&self, ctx: &Context, scope: &Scope, items: Vec<Item>, note: String) -> Reply {
        if items.is_empty() {
            return back(ui::note(
                tr("Nothing left to create", "Niente da creare"),
                &note,
            ));
        }
        let count = items.len().min(BATCH);
        let mut card=Card::new().title(format!("{}: {count} / {}",tr("Review","Controlla"),items.len()))
            .text(tr("Channels will use server defaults at the top level. Category names are hints only. New roles have no permissions.",
                "I canali useranno gli accessi del server. Le categorie indicate sono un promemoria: dovrai spostarci i canali. I nuovi ruoli non avranno permessi."));
        for (i, item) in items.iter().take(count).enumerate() {
            let text = match &item.parent {
                Some(p) => format!("{p} / {}", item.name),
                None => item.name.clone(),
            };
            card = card.field(
                format!("{}. {}", i + 1, item.kind.label()),
                session::display(&text),
            );
        }
        if !note.is_empty() {
            card = card.footer(note)
        }
        let more = items.len() > count;
        let mut reply = self
            .confirm(
                ctx,
                scope,
                Review::Create(items),
                card,
                &format!("{} {count}", tr("Create", "Crea")),
            )
            .await;
        if count > 1 {
            for i in 0..count {
                reply = reply.with_button(ui::button(
                    &format!("layout:omit:{}:{i}", ctx.interaction_id()),
                    &format!("{} {}", tr("Omit", "Escludi"), i + 1),
                ));
            }
        }
        if more {
            reply = reply.with_button(ui::button(
                &format!("layout:skip:{}", ctx.interaction_id()),
                tr("Skip this group", "Salta gruppo"),
            ))
        }
        reply
    }

    async fn create(&self, ctx: &Context, scope: &Scope, items: Vec<Item>) -> Result<Reply> {
        let id = scope.server.as_str();
        let api = self.client.server(&scope.server);
        let until = Instant::now() + Duration::from_millis(2200);
        let mut done = 0;
        for item in items.iter().take(BATCH) {
            if Instant::now() >= until {
                break;
            }
            let Some(server) = self.authorized(ctx, scope) else {
                return Ok(session::denied());
            };
            let Some(existing) = model::existing(&server) else {
                return Ok(incomplete());
            };
            let key = item.key();
            if existing.contains(&key) {
                return Ok(session::stale());
            }
            let claimed=sqlx::query("INSERT INTO layout_creations(server_id,resource,attempt) VALUES ($1,$2,$3) ON CONFLICT DO NOTHING")
                .bind(id).bind(&key).bind(ctx.interaction_id().as_str()).execute(&self.pool).await?;
            if claimed.rows_affected() != 1 {
                return Ok(session::stale());
            }
            let create = async {
                match item.kind.channel() {
                    Some(kind) => api.create_channel(&item.name, kind).await,
                    None => api.create_role(&item.name, Mask::zero()).await,
                }
            };
            match tokio::time::timeout_at(until, create).await {
                Ok(Ok(created)) => {
                    sqlx::query("UPDATE layout_creations SET created_id=$1 WHERE server_id=$2 AND resource=$3")
                        .bind(created.as_str()).bind(id).bind(key).execute(&self.pool).await?;
                    done += 1;
                }
                result => {
                    let definite = matches!(
                        result,
                        Ok(Err(torero::Error::MatadorApi {
                            status: 400 | 401 | 403 | 404 | 429,
                            ..
                        }))
                    );
                    if definite {
                        sqlx::query("DELETE FROM layout_creations WHERE server_id=$1 AND resource=$2 AND attempt=$3")
                            .bind(id).bind(key).bind(ctx.interaction_id().as_str()).execute(&self.pool).await?;
                    }
                    let why = if definite {
                        tr("Request refused", "Richiesta rifiutata")
                    } else {
                        tr(
                            "Unconfirmed. Check Matador",
                            "Esito incerto. Controlla su Matador",
                        )
                    };
                    return Ok(back(ui::note(
                        why,
                        &format!(
                            "{}: {done}. {}: {}",
                            tr("Created", "Creati"),
                            tr("Stopped at", "Interrotto su"),
                            session::display(&item.name)
                        ),
                    )));
                }
            }
        }
        let note = format!("{}: {done}", tr("Created", "Creati"));
        Ok(self
            .batch(ctx, scope, items.into_iter().skip(done).collect(), note)
            .await)
    }
}
