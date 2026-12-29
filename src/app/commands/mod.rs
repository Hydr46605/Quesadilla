pub mod about;
mod announce;
pub mod ping;
pub mod showcase;

pub use announce::Announcers;

use tokio::time::Instant;
use torero::commands::PermissionMask;
use torero::{Command, Reply, Result, Router};

use crate::app::greetings;
use crate::config::ServerSettings;

pub fn router(showcase_needs: PermissionMask, announcers: Announcers) -> Result<Router> {
    for_server(showcase_needs, announcers, None)
}

pub fn for_server(
    showcase_needs: PermissionMask,
    announcers: Announcers,
    settings: Option<&ServerSettings>,
) -> Result<Router> {
    let mut router = Router::new();
    let started = Instant::now();
    router.command(
        ping::definition(),
        move |_| async move { ping::status(started) },
    )?;
    router.button(ping::REFRESH, move |_| async move {
        Ok(ping::status(started)?.update())
    })?;
    router.command(about::definition(), |_| async { Ok(about::response()) })?;
    router.button(about::STYLE_BUTTON, |ctx| async move {
        Ok(about::change_style(&ctx))
    })?;
    register_showcase(&mut router, showcase_needs)?;
    announce::register(&mut router, announcers)?;
    register_help(&mut router, settings)?;
    Ok(router)
}

fn register_help(router: &mut Router, settings: Option<&ServerSettings>) -> Result<()> {
    let help = Command::chat("help", "See available commands");
    let admins = settings.map(|s| s.admins.clone());
    let config = greetings::definition();
    let lines = router
        .commands()
        .iter()
        .chain([&help])
        .filter(|command| !command.is_restricted())
        .map(|command| format!("/{}: {}", command.name(), command.description()))
        .collect::<Vec<_>>()
        .join("\n");
    router.command(help, move |ctx| {
        let mut text = lines.clone();
        let ids = ctx.ids();
        if let (Some(admins), Some(server), Some(person)) =
            (&admins, &ids.server_id, &ids.person_id)
            && admins.permits(server, person)
        {
            text.push_str(&format!("\n/{}: {}", config.name(), config.description()));
        }
        std::future::ready(Ok(Reply::private_message(text)))
    })?;
    Ok(())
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
