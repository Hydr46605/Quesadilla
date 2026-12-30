mod github;
mod panel;
mod store;
#[cfg(test)]
mod tests;
mod worker;

use std::sync::Arc;
use std::time::Duration;

use sqlx::AnyPool;
use tokio::time::timeout;
use torero::commands::PermissionMask as Mask;
use torero::ids::{MatadorId, ServerId};
use torero::{Client, Context, Result as ToreroResult, Router};

use super::session::{self, Pending, Scope};
use crate::config::ServerSettings;

pub(crate) const SYNC_INTERVAL_SECONDS: i64 = 7 * 60;
pub(crate) const CURRENT_INTERVAL_SECONDS: i64 = 60 * 60;
pub(crate) const RETRY_INTERVAL_SECONDS: i64 = 5 * 60;
pub(crate) const GITHUB_RELEASES: &str =
    "https://api.github.com/repos/Hydr46605/Quesadilla/releases?per_page=100";

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Release {
    pub tag: String,
    pub name: String,
    pub body: String,
    pub url: String,
    pub published_at: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct UpdateChannel {
    pub server: ServerId,
    pub channel: MatadorId,
    pub owner: MatadorId,
    pub enabled: bool,
    pub revision: i64,
    pub next_at: i64,
    pub lease_id: Option<String>,
    pub lease_until: Option<i64>,
}

pub(crate) struct Updates {
    pool: AnyPool,
    settings: Arc<ServerSettings>,
    client: Client,
    github: github::GitHub,
    pending: Pending<panel::Draft>,
}

pub(crate) fn register(
    router: &mut Router,
    settings: Arc<ServerSettings>,
    pool: AnyPool,
    client: Client,
) -> ToreroResult<()> {
    install(router, settings, pool, client, github::GitHub::production())
}

fn install(
    router: &mut Router,
    settings: Arc<ServerSettings>,
    pool: AnyPool,
    client: Client,
    github: github::GitHub,
) -> ToreroResult<()> {
    let languages = settings.languages.clone();
    let updates = Arc::new(Updates {
        pool,
        settings,
        client,
        github,
        pending: Pending::new(),
    });
    worker::start(Arc::downgrade(&updates));
    let handler = languages.wrap(move |ctx: Context| {
        let updates = updates.clone();
        async move {
            let Some(scope) = Scope::current(&ctx, &updates.settings) else {
                return Ok(session::denied());
            };
            if !scope.activated(&updates.settings, &updates.pool).await {
                return Ok(session::denied());
            }
            let reply = timeout(Duration::from_secs(3), updates.handle(&ctx, &scope)).await;
            Ok(match reply {
                Ok(Ok(reply)) => reply,
                _ => session::uncertain(),
            })
        }
    });
    router.button("updates", handler.clone())?;
    router.menu("updates", handler)?;
    Ok(())
}

impl Updates {
    async fn handle(&self, ctx: &Context, scope: &Scope) -> sqlx::Result<torero::Reply> {
        panel::handle(self, ctx, scope).await
    }

    fn manage_here(&self, ctx: &Context, scope: &Scope) -> bool {
        session::owner_manager(&self.settings, ctx, scope, Mask::MANAGE_SERVER)
    }

    fn page(&self, ctx: &Context, reply: torero::Reply) -> torero::Reply {
        self.settings.navigation.private_page(ctx, reply)
    }
}
