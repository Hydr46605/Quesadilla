use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use crate::app::interaction_context::InteractionContext;
use crate::matador::events::{InteractionEvent, InteractionKind};
use crate::matador::interactions::InteractionResponse;

type HandlerFuture = Pin<Box<dyn Future<Output = InteractionResponse> + Send>>;
type InteractionHandler = Arc<dyn Fn(InteractionContext) -> HandlerFuture + Send + Sync>;

pub struct InteractionRouter {
    commands: HashMap<String, InteractionHandler>,
    buttons: HashMap<String, InteractionHandler>,
    menus: HashMap<String, InteractionHandler>,
    forms: HashMap<String, InteractionHandler>,
    suggestions: HashMap<String, InteractionHandler>,
}

// 73 lines: registration and dispatch preserve one routing-table invariant; splitting them would duplicate handler ownership.
impl InteractionRouter {
    pub fn new() -> Self {
        Self {
            commands: HashMap::new(),
            buttons: HashMap::new(),
            menus: HashMap::new(),
            forms: HashMap::new(),
            suggestions: HashMap::new(),
        }
    }

    pub fn command<Handle, FutureType>(&mut self, name: &str, handler: Handle)
    where
        Handle: Fn(InteractionContext) -> FutureType + Send + Sync + 'static,
        FutureType: Future<Output = InteractionResponse> + Send + 'static,
    {
        register_handler(&mut self.commands, name, handler);
    }

    pub fn button<Handle, FutureType>(&mut self, name: &str, handler: Handle)
    where
        Handle: Fn(InteractionContext) -> FutureType + Send + Sync + 'static,
        FutureType: Future<Output = InteractionResponse> + Send + 'static,
    {
        register_handler(&mut self.buttons, name, handler);
    }

    pub fn menu<Handle, FutureType>(&mut self, name: &str, handler: Handle)
    where
        Handle: Fn(InteractionContext) -> FutureType + Send + Sync + 'static,
        FutureType: Future<Output = InteractionResponse> + Send + 'static,
    {
        register_handler(&mut self.menus, name, handler);
    }

    pub fn form<Handle, FutureType>(&mut self, name: &str, handler: Handle)
    where
        Handle: Fn(InteractionContext) -> FutureType + Send + Sync + 'static,
        FutureType: Future<Output = InteractionResponse> + Send + 'static,
    {
        register_handler(&mut self.forms, name, handler);
    }

    pub fn suggest<Handle, FutureType>(&mut self, name: &str, handler: Handle)
    where
        Handle: Fn(InteractionContext) -> FutureType + Send + Sync + 'static,
        FutureType: Future<Output = InteractionResponse> + Send + 'static,
    {
        register_handler(&mut self.suggestions, name, handler);
    }

    pub async fn route(&self, interaction: &InteractionEvent) -> InteractionResponse {
        let context = InteractionContext::new(interaction.clone());
        let Some(handler) = self.handler_for(&context) else {
            return InteractionResponse::private_message("That interaction is not available.");
        };
        handler(context).await
    }

    fn handler_for(&self, context: &InteractionContext) -> Option<InteractionHandler> {
        let name = context.name()?;
        match context.kind()? {
            InteractionKind::Chat | InteractionKind::Message | InteractionKind::Person => {
                exact_handler(&self.commands, name)
            }
            InteractionKind::Button => component_handler(&self.buttons, name),
            InteractionKind::Menu => component_handler(&self.menus, name),
            InteractionKind::Form => component_handler(&self.forms, name),
            InteractionKind::Suggest => component_handler(&self.suggestions, name),
            InteractionKind::Unknown => None,
        }
    }
}

impl Default for InteractionRouter {
    fn default() -> Self {
        Self::new()
    }
}

fn register_handler<Handle, FutureType>(
    handlers: &mut HashMap<String, InteractionHandler>,
    name: &str,
    handler: Handle,
) where
    Handle: Fn(InteractionContext) -> FutureType + Send + Sync + 'static,
    FutureType: Future<Output = InteractionResponse> + Send + 'static,
{
    let previous = handlers.insert(name.to_owned(), erase_handler(handler));
    assert!(
        previous.is_none(),
        "duplicate interaction handler for {name}"
    );
}

fn erase_handler<Handle, FutureType>(handler: Handle) -> InteractionHandler
where
    Handle: Fn(InteractionContext) -> FutureType + Send + Sync + 'static,
    FutureType: Future<Output = InteractionResponse> + Send + 'static,
{
    let handler = Arc::new(handler);
    Arc::new(move |context| -> HandlerFuture { Box::pin(handler(context)) })
}

fn exact_handler(
    handlers: &HashMap<String, InteractionHandler>,
    name: &str,
) -> Option<InteractionHandler> {
    handlers.get(name).cloned()
}

fn component_handler(
    handlers: &HashMap<String, InteractionHandler>,
    name: &str,
) -> Option<InteractionHandler> {
    exact_handler(handlers, name).or_else(|| prefix_handler(handlers, name))
}

fn prefix_handler(
    handlers: &HashMap<String, InteractionHandler>,
    name: &str,
) -> Option<InteractionHandler> {
    let (prefix, _) = name.split_once(':')?;
    handlers.get(prefix).cloned()
}
