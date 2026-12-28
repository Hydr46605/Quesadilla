use futures_util::StreamExt;

use crate::error::Result;
use crate::matador::client::MatadorClient;
use crate::matador::commands::CommandDefinition;
use crate::matador::ids::{MatadorId, ServerId};

const COMMAND_DELETE_CONCURRENCY: usize = 4;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CommandRegistration {
    Global { prune_server_scoped_commands: bool },
    Server(ServerId),
}

impl CommandRegistration {
    pub fn server_id(&self) -> Option<&ServerId> {
        match self {
            Self::Global { .. } => None,
            Self::Server(server_id) => Some(server_id),
        }
    }

    fn prunes_server_scoped_commands(&self) -> bool {
        matches!(
            self,
            Self::Global {
                prune_server_scoped_commands: true
            }
        )
    }
}

impl Default for CommandRegistration {
    fn default() -> Self {
        Self::Global {
            prune_server_scoped_commands: false,
        }
    }
}

pub async fn register_commands(
    client: &MatadorClient,
    definitions: &[CommandDefinition],
    registration: &CommandRegistration,
) -> Result<()> {
    let application = client.fetch_bot_application().await?;
    client
        .replace_commands(&application.id, definitions, registration.server_id())
        .await?;
    let pruned_count = prune_if_enabled(client, &application.id, registration).await?;
    tracing::info!(
        command_count = definitions.len(),
        server_scoped = registration.server_id().is_some(),
        prune_server_scoped_commands = registration.prunes_server_scoped_commands(),
        pruned_server_scoped_count = pruned_count,
        "registered Matador commands"
    );
    Ok(())
}

async fn prune_if_enabled(
    client: &MatadorClient,
    application_id: &MatadorId,
    registration: &CommandRegistration,
) -> Result<usize> {
    if !registration.prunes_server_scoped_commands() {
        return Ok(0);
    }
    prune_server_scoped_commands(client, application_id).await
}

async fn prune_server_scoped_commands(
    client: &MatadorClient,
    application_id: &MatadorId,
) -> Result<usize> {
    let commands = client.fetch_commands(application_id).await?;
    let command_ids = commands
        .into_iter()
        .filter(|command| command.server_id.is_some())
        .map(|command| command.id)
        .collect();
    delete_command_rows(client, application_id, command_ids).await
}

async fn delete_command_rows(
    client: &MatadorClient,
    application_id: &MatadorId,
    command_ids: Vec<MatadorId>,
) -> Result<usize> {
    let command_count = command_ids.len();
    let mut outcomes =
        futures_util::stream::iter(command_ids.into_iter().map(|command_id| async move {
            client.delete_command(application_id, &command_id).await
        }))
        .buffer_unordered(COMMAND_DELETE_CONCURRENCY);
    while let Some(outcome) = outcomes.next().await {
        outcome?;
    }
    Ok(command_count)
}
