pub mod about;
mod announce;
pub mod ping;
pub mod showcase;

pub use announce::Announcers;

use std::future::Future;

use crate::app::interaction_context::InteractionContext;
use crate::app::interaction_router::InteractionRouter;
use crate::matador::commands::{CommandDefinition, PermissionMask};
use crate::matador::interactions::InteractionResponse;

/// Commands are registered once, under the same name for HTTP and gateway dispatch.
#[derive(Default)]
pub struct CommandCatalog {
    definitions: Vec<CommandDefinition>,
    router: InteractionRouter,
}

impl CommandCatalog {
    pub fn register<F, Fut>(&mut self, definition: CommandDefinition, handler: F)
    where
        F: Fn(InteractionContext) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = InteractionResponse> + Send + 'static,
    {
        self.router.command(definition.name(), handler);
        self.definitions.push(definition);
    }

    pub fn definitions(&self) -> &[CommandDefinition] {
        &self.definitions
    }

    pub fn into_router(self) -> InteractionRouter {
        self.router
    }

    fn register_help(&mut self) {
        let help = CommandDefinition::chat("help", "List the bot commands");
        let lines = self
            .definitions
            .iter()
            .chain([&help])
            .filter(|command| !command.is_restricted())
            .map(|command| format!("/{}: {}", command.name(), command.description()))
            .collect::<Vec<_>>()
            .join("\n");
        self.register(help, move |_| {
            std::future::ready(InteractionResponse::private_message(lines.clone()))
        });
    }
}

pub fn catalog(showcase_needs: PermissionMask) -> CommandCatalog {
    configured_catalog(showcase_needs, Announcers::default())
}

pub fn configured_catalog(
    showcase_needs: PermissionMask,
    announcers: Announcers,
) -> CommandCatalog {
    let mut catalog = CommandCatalog::default();
    catalog.register(ping::definition(), |_| async { ping::response() });
    catalog.register(about::definition(), |_| async { about::response() });
    catalog.register(
        showcase::definition().needs(showcase_needs),
        |context| async move { showcase::response(&context) },
    );
    register_showcase(&mut catalog.router);
    catalog
        .router
        .button(about::STYLE_BUTTON, |context| async move {
            about::change_style(&context)
        });
    announce::register(&mut catalog, announcers);
    catalog.register_help();
    catalog
}

pub fn definitions() -> Vec<CommandDefinition> {
    catalog(PermissionMask::zero()).definitions
}

pub fn interaction_router() -> InteractionRouter {
    catalog(PermissionMask::zero()).into_router()
}

fn register_showcase(router: &mut InteractionRouter) {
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
}
