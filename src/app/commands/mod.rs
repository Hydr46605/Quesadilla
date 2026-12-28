pub mod about;
mod announce;
pub mod ping;
pub mod showcase;

pub use announce::Announcers;

use torero::commands::PermissionMask;
use torero::{Command, Reply, Result, Router};

pub fn router(showcase_needs: PermissionMask, announcers: Announcers) -> Result<Router> {
    let mut router = Router::new();
    router.command(ping::definition(), |_| async { Ok(ping::response()) })?;
    router.command(about::definition(), |_| async { Ok(about::response()) })?;
    router.button(about::STYLE_BUTTON, |ctx| async move {
        Ok(about::change_style(&ctx))
    })?;
    register_showcase(&mut router, showcase_needs)?;
    announce::register(&mut router, announcers)?;
    register_help(&mut router)?;
    Ok(router)
}

fn register_help(router: &mut Router) -> Result<()> {
    let help = Command::chat("help", "List the bot commands");
    let lines = router
        .commands()
        .iter()
        .chain([&help])
        .filter(|command| !command.is_restricted())
        .map(|command| format!("/{}: {}", command.name(), command.description()))
        .collect::<Vec<_>>()
        .join("\n");
    router.command(help, move |_| {
        std::future::ready(Ok(Reply::private_message(lines.clone())))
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
