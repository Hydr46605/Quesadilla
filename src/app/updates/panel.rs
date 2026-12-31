use torero::components::{Card, Menu, MenuChoice};
use torero::events::InteractionKind;
use torero::ids::MatadorId;
use torero::{Context, Reply};

use super::store::Store;
use super::{UpdateChannel, Updates};
use crate::app::language::tr;
use crate::app::session::{self, Scope};
use crate::app::ui;

#[derive(Clone)]
pub(super) struct Draft {
    channel: MatadorId,
    revision: i64,
}

pub(super) async fn handle(updates: &Updates, ctx: &Context, scope: &Scope) -> sqlx::Result<Reply> {
    if !updates.manage_here(ctx, scope) {
        return Ok(session::denied());
    }
    let args = ctx
        .component_argument()
        .unwrap_or_default()
        .split(':')
        .collect::<Vec<_>>();
    if ctx.kind() == Some(InteractionKind::Menu) {
        return menu(updates, ctx, scope, &args).await;
    }
    let reply = match args.as_slice() {
        [] | [""] => home(updates, ctx, scope).await?,
        ["new"] => channel_picker(updates, ctx, scope, 0).await?,
        ["change", revision] => {
            let Ok(revision) = revision.parse::<i64>() else {
                return Ok(session::stale());
            };
            channel_picker(updates, ctx, scope, revision).await?
        }
        ["confirm", nonce] => confirm(updates, ctx, scope, nonce).await?,
        ["pause", revision] => set_enabled(updates, ctx, scope, revision, false).await?,
        ["resume", revision] => set_enabled(updates, ctx, scope, revision, true).await?,
        ["check", revision] => check_now(updates, ctx, scope, revision).await?,
        _ => session::stale(),
    };
    Ok(reply)
}

fn channel_name(updates: &Updates, scope: &Scope, channel: &MatadorId) -> String {
    updates
        .settings
        .admins
        .directory
        .server(&scope.server)
        .and_then(|server| {
            server
                .text_channels()
                .get(channel)
                .map(|name| name.to_string())
        })
        .map(|name| format!("#{}", session::display(&name)))
        .unwrap_or_else(|| channel.to_string())
}

fn next_label(next_at: i64) -> String {
    let seconds = next_at - session::now();
    if seconds <= 0 {
        return tr("at the next worker pass", "al prossimo passaggio").into();
    }
    let minutes = (seconds + 59) / 60;
    if minutes < 60 {
        return format!("{} {}", minutes, tr("minutes", "minuti"));
    }
    format!("{} {}", (minutes + 59) / 60, tr("hours", "ore"))
}

async fn home(updates: &Updates, ctx: &Context, scope: &Scope) -> sqlx::Result<Reply> {
    let store = Store(updates.pool.clone());
    let current = store.get(&scope.server).await?;
    let mut card = Card::new()
        .title(tr("Bot updates", "Aggiornamenti del bot"))
        .text(tr(
            "Publish stable Quesadilla 2.x GitHub Releases in English. Existing posts are detected through bot-authored markers, while missing releases sync oldest first with about seven minutes between posts.",
            "Pubblica le release stabili 2.x di Quesadilla in inglese. I messaggi esistenti sono riconosciuti tramite marcatori scritti dal bot; le release mancanti arrivano dalla più vecchia alla più recente, circa ogni sette minuti.",
        ));
    let mut reply;
    if let Some(current) = current {
        card = card
            .field(
                tr("Status", "Stato"),
                if current.enabled {
                    tr("Enabled", "Attivo")
                } else {
                    tr("Paused", "In pausa")
                },
            )
            .field(
                tr("Channel", "Canale"),
                channel_name(updates, scope, &current.channel),
            );
        if current.enabled {
            card = card.field(
                tr("Next check", "Prossimo controllo"),
                next_label(current.next_at),
            );
        }
        let card = ui::illustrated(card, updates.settings.tools_art.as_deref())
            .expect("validated tools picture");
        reply = ui::private(card)
            .with_button(ui::button(
                &format!("updates:change:{}", current.revision),
                tr("Change channel", "Cambia canale"),
            ))
            .with_button(if current.enabled {
                ui::button(
                    &format!("updates:pause:{}", current.revision),
                    tr("Pause", "Sospendi"),
                )
            } else {
                ui::primary(
                    &format!("updates:resume:{}", current.revision),
                    tr("Resume", "Riprendi"),
                )
            });
        if current.enabled {
            reply = reply.with_button(ui::button(
                &format!("updates:check:{}", current.revision),
                tr("Check now", "Controlla ora"),
            ));
        }
    } else {
        card = card.field(
            tr("No channel configured", "Nessun canale configurato"),
            tr(
                "Choose a dedicated channel. The first synchronization starts after confirmation.",
                "Scegli un canale dedicato. La prima sincronizzazione inizia dopo la conferma.",
            ),
        );
        let card = ui::illustrated(card, updates.settings.tools_art.as_deref())
            .expect("validated tools picture");
        reply = ui::private(card).with_button(ui::primary(
            "updates:new",
            tr("Choose update channel", "Scegli il canale aggiornamenti"),
        ));
    }
    reply = reply.with_button(ui::button("open-setup", tr("Setup", "Configurazione")));
    Ok(updates.page(ctx, reply))
}

async fn channel_picker(
    updates: &Updates,
    ctx: &Context,
    scope: &Scope,
    revision: i64,
) -> sqlx::Result<Reply> {
    let Some(server) = updates.settings.admins.directory.server(&scope.server) else {
        return Ok(session::stale());
    };
    let mut channels = server
        .text_channels()
        .iter()
        .map(|(id, name)| (id.clone(), name.clone()))
        .collect::<Vec<_>>();
    channels.sort_by(|a, b| a.1.cmp(&b.1).then(a.0.as_str().cmp(b.0.as_str())));
    let choices = channels
        .into_iter()
        .take(25)
        .map(|(id, name)| {
            MenuChoice::new(
                id.as_str(),
                format!(
                    "#{}",
                    session::display(&name).chars().take(45).collect::<String>()
                ),
            )
            .expect("channel choice")
        })
        .collect::<Vec<_>>();
    if choices.is_empty() {
        return Ok(ui::note(
            tr("No channel available", "Nessun canale disponibile"),
            tr(
                "I need to see at least one text or announcement channel.",
                "Devo vedere almeno un canale testuale o annunci.",
            ),
        )
        .with_button(ui::button("updates", tr("Back", "Indietro"))));
    }
    let nonce = ctx.interaction_id().as_str().to_owned();
    let initial = server
        .text_channels()
        .keys()
        .next()
        .cloned()
        .unwrap_or_else(|| scope.channel.clone());
    if !updates
        .pending
        .offer(
            scope,
            ctx,
            Draft {
                channel: initial,
                revision,
            },
        )
        .await
    {
        return Ok(session::stale());
    }
    let picker = Menu::new(
        ui::component(&format!("updates:channel:{nonce}")),
        Some(tr("Update channel", "Canale aggiornamenti").into()),
        choices,
    )
    .expect("update channel picker");
    Ok(updates.page(
        ctx,
        ui::scene(
            tr("Choose the update channel", "Scegli il canale aggiornamenti"),
            tr(
                "Use a dedicated channel. Members should not delete or imitate release posts.",
                "Usa un canale dedicato. I membri non dovrebbero eliminare o imitare i messaggi delle release.",
            ),
            updates.settings.channel_art.as_deref(),
        )
        .with_menu(picker)
        .with_button(ui::button("updates", tr("Cancel", "Annulla"))),
    ))
}

async fn menu(
    updates: &Updates,
    ctx: &Context,
    scope: &Scope,
    args: &[&str],
) -> sqlx::Result<Reply> {
    let ["channel", nonce] = args else {
        return Ok(session::stale());
    };
    let Some(mut draft) = updates.pending.take(scope, nonce).await else {
        return Ok(session::stale());
    };
    let Some(channel) = ctx
        .values()
        .first()
        .and_then(|value| MatadorId::parse(value).ok())
    else {
        return Ok(session::stale());
    };
    let exists = updates
        .settings
        .admins
        .directory
        .server(&scope.server)
        .is_some_and(|server| server.text_channels().contains_key(&channel));
    if !exists {
        return Ok(session::stale());
    }
    draft.channel = channel;
    if !updates.pending.offer(scope, ctx, draft.clone()).await {
        return Ok(session::stale());
    }
    let card = Card::new()
        .title(tr("Confirm update channel", "Conferma il canale aggiornamenti"))
        .text(tr(
            "Quesadilla will scan the newest channel history, keep existing bot-authored release posts as evidence and publish only missing stable 2.x releases.",
            "Quesadilla esaminerà la cronologia più recente, userà come prova solo i post delle release scritti dal bot e pubblicherà soltanto le release stabili 2.x mancanti.",
        ))
        .field(tr("Channel", "Canale"), channel_name(updates, scope, &draft.channel))
        .field(
            tr("Synchronization", "Sincronizzazione"),
            tr(
                "Oldest release first, at most one post every seven minutes. Release notes remain in English.",
                "Dalla release più vecchia, al massimo un post ogni sette minuti. Le note restano in inglese.",
            ),
        )
        .footer(tr(
            "Do not choose a channel where members can imitate or delete release posts.",
            "Non scegliere un canale dove i membri possono imitare o eliminare i post delle release.",
        ));
    let card = ui::illustrated(card, updates.settings.channel_art.as_deref())
        .expect("validated channel picture");
    let nonce = ctx.interaction_id();
    Ok(updates.page(
        ctx,
        ui::private(card)
            .with_button(ui::primary(
                &format!("updates:confirm:{nonce}"),
                tr("Enable bot updates", "Attiva aggiornamenti"),
            ))
            .with_button(ui::button("updates", tr("Cancel", "Annulla"))),
    ))
}

async fn confirm(
    updates: &Updates,
    ctx: &Context,
    scope: &Scope,
    nonce: &str,
) -> sqlx::Result<Reply> {
    let Some(draft) = updates.pending.take(scope, nonce).await else {
        return Ok(session::stale());
    };
    let valid = updates
        .settings
        .admins
        .directory
        .server(&scope.server)
        .is_some_and(|server| {
            server.owner_id() == Some(&scope.person)
                && server.text_channels().contains_key(&draft.channel)
        });
    if !valid {
        return Ok(session::stale());
    }
    let update = UpdateChannel {
        server: scope.server.clone(),
        channel: draft.channel,
        owner: scope.person.clone(),
        enabled: true,
        revision: draft.revision,
        next_at: session::now(),
        lease_id: None,
        lease_until: None,
    };
    if !Store(updates.pool.clone())
        .configure(&update, session::now())
        .await?
    {
        return Ok(session::stale());
    }
    Ok(updates.page(
        ctx,
        ui::note(
            tr("Bot updates enabled", "Aggiornamenti attivati"),
            tr(
                "The worker will scan the channel and publish the first missing release shortly.",
                "Il worker esaminerà il canale e pubblicherà a breve la prima release mancante.",
            ),
        )
        .with_button(ui::button("updates", tr("Bot updates", "Aggiornamenti")))
        .with_button(ui::button("open-setup", tr("Setup", "Configurazione"))),
    ))
}

async fn set_enabled(
    updates: &Updates,
    ctx: &Context,
    scope: &Scope,
    revision: &str,
    enabled: bool,
) -> sqlx::Result<Reply> {
    let Ok(revision) = revision.parse::<i64>() else {
        return Ok(session::stale());
    };
    if !Store(updates.pool.clone())
        .set_enabled(&scope.server, revision, enabled, session::now())
        .await?
    {
        return Ok(session::stale());
    }
    home(updates, ctx, scope).await
}

async fn check_now(
    updates: &Updates,
    ctx: &Context,
    scope: &Scope,
    revision: &str,
) -> sqlx::Result<Reply> {
    let Ok(revision) = revision.parse::<i64>() else {
        return Ok(session::stale());
    };
    if !Store(updates.pool.clone())
        .check_now(&scope.server, revision, session::now())
        .await?
    {
        return Ok(session::stale());
    }
    home(updates, ctx, scope).await
}
