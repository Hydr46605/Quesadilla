pub mod actions;
pub mod archive;
pub mod delivery;
pub mod panel;
pub mod queue;
pub mod retention;
pub mod setup;
pub mod store;
pub mod tools;
pub mod transcript;

pub use delivery::RoomJobs;
pub use setup::RoomSetup;
pub use store::{Room, Rooms};
pub use tools::Tool;

use serde::{Deserialize, Serialize};
use torero::ids::MatadorId;

/// Grace after which a creating or uncertain reservation is shown to admins
/// for manual recovery, and a queued creation is no longer written.
pub const GRACE: i64 = 300;

/// Frozen into each ticket. Editing the template only affects new tickets.
#[derive(Clone, Serialize, Deserialize, PartialEq)]
pub struct RoomConfig {
    pub category: MatadorId,
    pub staff: MatadorId,
    pub prefix: String,
    #[serde(default)]
    pub archive_category: Option<MatadorId>,
    #[serde(default)]
    pub transcript: bool,
    #[serde(default)]
    pub retention: Option<Retention>,
}

/// Owner-approved automatic removal of closed ticket channels. The approval
/// interaction id proves the owner saw the warning when enabling it.
#[derive(Clone, Serialize, Deserialize, PartialEq)]
pub struct Retention {
    pub owner: MatadorId,
    pub approval: MatadorId,
    pub hours: i64,
}

pub fn valid_prefix(value: &str) -> bool {
    (2..=16).contains(&value.len())
        && value
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !value.starts_with('-')
        && !value.ends_with('-')
}

/// Human-readable label for a configured automatic-removal delay.
pub(super) fn retention_label(hours: i64) -> &'static str {
    use crate::app::language::tr;
    match hours {
        1 => tr("1 hour after closing", "1 ora dopo la chiusura"),
        24 => tr("1 day after closing", "1 giorno dopo la chiusura"),
        168 => tr("7 days after closing", "7 giorni dopo la chiusura"),
        _ => tr("Off (kept indefinitely)", "Disattiva (conservati sempre)"),
    }
}

impl super::Desk {
    /// Every `desk:room:` interaction, dispatched before any legacy route.
    pub async fn route_room(
        &self,
        ctx: &torero::Context,
        scope: &super::Scope,
        args: &[&str],
    ) -> sqlx::Result<torero::Reply> {
        use torero::events::InteractionKind;
        let setup_route = matches!(
            args.first(),
            Some(
                &"setup"
                    | &"begin"
                    | &"cat"
                    | &"role"
                    | &"prefix"
                    | &"default"
                    | &"disable"
                    | &"destination"
                    | &"noarchive"
                    | &"mode"
                    | &"retention",
            )
        );
        if setup_route {
            if !scope.admin {
                return Ok(crate::app::session::denied());
            }
            // Menu kinds only for the paginated pickers, forms never, buttons
            // for everything else.
            let kind_ok = match args.first() {
                Some(&"cat" | &"role" | &"destination" | &"retention") => matches!(
                    ctx.kind(),
                    Some(InteractionKind::Menu | InteractionKind::Button)
                ),
                _ => ctx.kind() == Some(InteractionKind::Button),
            };
            if !kind_ok {
                return Ok(crate::app::session::stale());
            }
            let template = self.tickets.template(scope).await?;
            return self.room_setup(ctx, scope, &template, args).await;
        }
        self.room_action(ctx, scope, args).await
    }
}
