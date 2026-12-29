pub mod about;
mod announce;
mod help;
pub mod ping;
pub mod showcase;

pub use announce::Announcers;
pub(super) use announce::OPEN as ANNOUNCE;
pub(super) use help::OPEN as HELP;

use std::sync::Arc;

use torero::commands::PermissionMask;
use torero::{Result, Router};

use crate::config::AppConfig;

pub fn router(showcase_needs: PermissionMask, announcers: Announcers) -> Result<Router> {
    build(showcase_needs, announcers, None)
}

pub fn configured(config: &AppConfig, announcers: Announcers) -> Result<Router> {
    build(config.showcase_needs, announcers, Some(config))
}

fn build(
    showcase_needs: PermissionMask,
    announcers: Announcers,
    config: Option<&AppConfig>,
) -> Result<Router> {
    let mut router = Router::new();
    let announcers = Arc::new(announcers);
    let languages = config
        .and_then(|c| c.servers.as_ref())
        .map(|s| s.languages.clone())
        .unwrap_or_default();
    let directory = config
        .and_then(|c| c.servers.as_ref())
        .map(|s| s.admins.directory.clone());
    ping::register(
        &mut router,
        config.and_then(|c| c.ping_picture.clone()),
        directory.clone(),
        &languages,
    )?;
    about::register(&mut router, directory, &languages)?;
    if showcase_needs.bits() != 0 {
        register_showcase(&mut router, showcase_needs)?;
    }
    announce::register(&mut router, announcers.clone(), &languages)?;
    help::register(&mut router, config, announcers, &languages)?;
    Ok(router)
}

fn register_showcase(router: &mut Router, needs: PermissionMask) -> Result<()> {
    router.command(showcase::definition().needs(needs), |ctx| async move {
        Ok(showcase::response(&ctx))
    })?;
    router.button(showcase::UPDATE_BUTTON, |_| async {
        Ok(showcase::update_response())
    })?;
    router.button(showcase::FORM_BUTTON, |_| async {
        Ok(showcase::form_response())
    })?;
    router.menu(showcase::MENU, |ctx| async move {
        Ok(showcase::menu_response(&ctx))
    })?;
    router.form(showcase::FORM, |ctx| async move {
        Ok(showcase::feedback_response(&ctx))
    })?;
    router.suggest(showcase::NAME, |_| async { Ok(showcase::suggestions()) })?;
    Ok(())
}
