use torero::commands::PermissionMask;
use torero::components::Card;
use torero::ids::MatadorId;
use torero::messages::MessagePayload;
use torero::resources::{Overwrite, Target};

use sqlx::AnyPool;
use torero::Client;

use super::delivery;
use super::store::{Room, Rooms};
use crate::app::language::tr;
use crate::app::session::{self, Scope};
use crate::app::ui;

/// After a confirmed archive, create the optional private archive entry.
/// Never a move: the original channel stays in place. The attempt is
/// marked before creating so an ambiguous outcome is never retried.
pub async fn archive_entry(
    pool: AnyPool,
    settings: std::sync::Arc<crate::config::ServerSettings>,
    client: Client,
    scope: &Scope,
    archived: &Room,
) {
    let Some(category) = &archived.config.archive_category else {
        return;
    };
    if archived.archive_channel.is_some() {
        return;
    }
    let rooms = Rooms(pool.clone());
    if !matches!(rooms.archive_attempt(scope, archived).await, Ok(true)) {
        return;
    }
    let report = |issue: &str| {
        tracing::warn!(ticket = %archived.id, issue, "archive entry not created");
    };
    let Some(bot) = settings.admins.directory.bot_id() else {
        report("bot identity unknown");
        return;
    };
    let Some(server) = settings.admins.directory.server(&scope.server) else {
        report("server snapshot missing");
        return;
    };
    // The frozen destination is revalidated against the live snapshot: it
    // must still be a category and the frozen staff role must still exist.
    if server
        .channel_description(category)
        .is_none_or(|description| description.kind != "category")
    {
        report("archive category missing or not a category");
        return;
    }
    let staff_exists = MatadorId::parse(&archived.staff_role)
        .ok()
        .is_some_and(|role| server.role_name(&role).is_some());
    if !staff_exists {
        report("staff role missing from snapshot");
        return;
    }
    let known: std::collections::HashSet<String> = server
        .channel_ids()
        .map(|ids| ids.iter().map(|id| id.as_str().to_owned()).collect())
        .unwrap_or_default();
    let rules = || -> Option<Vec<Overwrite>> {
        let everyone = Overwrite::new(
            Target::Role(MatadorId::parse(scope.server.as_str()).ok()?),
            PermissionMask::zero(),
            PermissionMask::VIEW_CHANNELS,
        )
        .ok()?;
        let staff = Overwrite::new(
            Target::Role(MatadorId::parse(&archived.staff_role).ok()?),
            delivery::access(),
            PermissionMask::zero(),
        )
        .ok()?;
        let bot_rule = Overwrite::new(
            Target::Member(bot.clone()),
            delivery::access(),
            PermissionMask::zero(),
        )
        .ok()?;
        Some(vec![everyone, staff, bot_rule])
    };
    let Some(rules) = rules() else {
        report("rules could not be built");
        return;
    };
    let name = format!("closed-{:04}", archived.number);
    let created = client
        .server(&scope.server)
        .create_text_channel(&name, category, &rules)
        .await;
    let Ok(id) = created else {
        report("create not confirmed");
        return;
    };
    if known.contains(id.as_str())
        || id == *category
        || id.as_str() == scope.server.as_str()
        || Some(id.as_str()) == archived.channel.as_deref()
    {
        report("receipt names a pre-existing channel");
        return;
    }
    // Only a fully verified receipt is persisted and used.
    if !matches!(
        rooms.archive_created(scope, archived, id.as_str()).await,
        Ok(true)
    ) {
        report("receipt could not be persisted");
        return;
    }
    let mut card = Card::new()
        .title(format!(
            "#{} {}",
            archived.number,
            session::display(&archived.subject)
        ))
        .text(format!(
            "{} · <#{}>",
            tr("Archived ticket", "Ticket archiviato"),
            archived.channel.as_deref().unwrap_or_default()
        ));
    if let Some(reason) = &archived.reason {
        card = card.field(
            tr("Close reason", "Motivo di chiusura"),
            session::display(reason),
        );
    }
    let card =
        ui::illustrated(card, settings.ticket_archive_scene()).expect("validated ticket artwork");
    let payload = MessagePayload::default()
        .with_card(card)
        .with_card(
            Card::new()
                .title(tr("Request", "Richiesta"))
                .text(session::display(&archived.body)),
        )
        .without_previews();
    // Best-effort entry card; the entry channel exists either way and the
    // transcript export carries the content when configured.
    let _ = client.channel(&id).send(&payload).await;
    // Refresh the persistent panel from the freshest row so the archived
    // controls reflect the finished archive. Never re-sent, only edited.
    if let (Some(source), Some(panel)) = (&archived.channel, &archived.panel)
        && let (Ok(source), Ok(panel)) = (MatadorId::parse(source), MatadorId::parse(panel))
        && let Ok(Some(current)) = rooms.find(scope, &archived.id).await
    {
        let _ = client
            .channel(&source)
            .edit_message(&panel, &super::panel::panel(&settings, &current))
            .await;
    }
}
