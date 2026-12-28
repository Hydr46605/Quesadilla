pub mod about;
pub mod ping;
pub mod showcase;

use crate::app::interaction_router::InteractionRouter;
use crate::matador::commands::CommandDefinition;

pub fn definitions() -> Vec<CommandDefinition> {
    vec![
        ping::definition(),
        about::definition(),
        showcase::definition(),
    ]
}

pub fn interaction_router() -> InteractionRouter {
    let mut router = InteractionRouter::new();
    router.command(ping::NAME, |_| async { ping::response() });
    router.command(about::NAME, |_| async { about::response() });
    router.command(showcase::NAME, |context| async move {
        showcase::response(&context)
    });
    router.button(showcase::UPDATE_BUTTON, |_| async {
        showcase::update_response()
    });
    router.button(showcase::FORM_BUTTON, |_| async {
        showcase::form_response()
    });
    router.menu(showcase::MENU, |context| async move {
        showcase::menu_response(&context)
    });
    router.form(showcase::FORM, |context| async move {
        showcase::feedback_response(&context)
    });
    router.suggest(showcase::NAME, |_| async { showcase::suggestions() });
    router
}
