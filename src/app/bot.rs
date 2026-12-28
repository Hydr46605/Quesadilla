use std::future::Future;
use std::sync::Arc;

#[cfg(unix)]
use tokio::signal::unix::{SignalKind, signal};

use crate::app::command_registration::{self, CommandRegistration};
use crate::app::commands::{self, CommandCatalog};
use crate::app::interaction_workers::InteractionWorkers;
use crate::app::server_installations::ServerInstallations;
use crate::error::Result;
use crate::matador::client::MatadorClient;
use crate::matador::events::{GatewayEvent, InteractionEvent, ReadyEvent};
use crate::matador::gateway::MatadorGateway;
use crate::matador::ids::ServerId;

pub struct Bot {
    client: MatadorClient,
    gateway: MatadorGateway,
    command_registration: CommandRegistration,
    commands: Option<CommandCatalog>,
}

impl Bot {
    pub fn new(
        client: MatadorClient,
        gateway: MatadorGateway,
        command_registration: CommandRegistration,
    ) -> Self {
        Self {
            client,
            gateway,
            command_registration,
            commands: None,
        }
    }

    #[must_use]
    pub fn with_commands(mut self, commands: CommandCatalog) -> Self {
        self.commands = Some(commands);
        self
    }

    pub async fn run(self) -> Result<()> {
        self.run_until(shutdown_signal()).await
    }

    /// Stop receiving events before draining workers, even if the signal fails.
    pub async fn run_until(self, shutdown: impl Future<Output = Result<()>>) -> Result<()> {
        let catalog = self
            .commands
            .unwrap_or_else(|| commands::catalog(Default::default()));
        tokio::pin!(shutdown);
        tokio::select! {
            biased;
            signal = &mut shutdown => return signal,
            registration = command_registration::register_commands(
                &self.client, catalog.definitions(), &self.command_registration
            ) => registration?,
        }
        let router = Arc::new(catalog.into_router());
        let workers = InteractionWorkers::new(self.client, router);
        let result = listen_until(&self.gateway, &workers, shutdown).await;
        workers.shutdown().await;
        result
    }
}

async fn listen_until(
    gateway: &MatadorGateway,
    workers: &InteractionWorkers,
    shutdown: impl Future<Output = Result<()>>,
) -> Result<()> {
    let installations = ServerInstallations::default();
    let listening = gateway.listen(|event| submit_gateway_event(workers, &installations, event));
    tokio::select! {
        result = listening => result,
        signal = shutdown => signal,
    }
}

#[cfg(unix)]
async fn shutdown_signal() -> Result<()> {
    let mut terminate = signal(SignalKind::terminate())?;
    tokio::select! {
        result = tokio::signal::ctrl_c() => result?,
        _ = terminate.recv() => {}
    }
    Ok(())
}

#[cfg(not(unix))]
async fn shutdown_signal() -> Result<()> {
    Ok(tokio::signal::ctrl_c().await?)
}

async fn submit_gateway_event(
    workers: &InteractionWorkers,
    installations: &ServerInstallations,
    event: GatewayEvent,
) {
    match event {
        GatewayEvent::Ready(ready) => record_ready_installations(installations, ready),
        GatewayEvent::ServerCreated(server_id) => record_server_created(installations, server_id),
        GatewayEvent::ServerDeleted(server_id) => record_server_deleted(installations, server_id),
        GatewayEvent::Interaction(interaction) => submit_interaction(workers, interaction).await,
        GatewayEvent::Ignored => {}
    }
}

fn record_ready_installations(installations: &ServerInstallations, ready: ReadyEvent) {
    let server_count = installations.replace(ready.into_server_ids());
    tracing::info!(server_count, "gateway is ready");
}

fn record_server_created(installations: &ServerInstallations, server_id: ServerId) {
    let server_count = installations.insert(server_id);
    tracing::info!(server_count, "server installation added");
}

fn record_server_deleted(installations: &ServerInstallations, server_id: ServerId) {
    let server_count = installations.remove(&server_id);
    tracing::info!(server_count, "server installation removed");
}

async fn submit_interaction(workers: &InteractionWorkers, interaction: Box<InteractionEvent>) {
    if let Err(error) = workers.submit(interaction).await {
        tracing::warn!(%error, "dropping an interaction");
    }
}
