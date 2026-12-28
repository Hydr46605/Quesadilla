use crate::app::command_registration::{self, CommandRegistration};
use crate::app::commands;
use crate::app::interaction_workers::InteractionWorkers;
use crate::app::server_installations::ServerInstallations;
use std::sync::Arc;

use crate::error::Result;
use crate::matador::client::MatadorClient;
use crate::matador::events::{GatewayEvent, InteractionEvent, ReadyEvent};
use crate::matador::gateway::MatadorGateway;
use crate::matador::ids::ServerId;

pub struct Bot {
    client: MatadorClient,
    gateway: MatadorGateway,
    command_registration: CommandRegistration,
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
        }
    }

    pub async fn run(self) -> Result<()> {
        self.register_commands().await?;
        let router = Arc::new(commands::interaction_router());
        let workers = InteractionWorkers::new(self.client.clone(), router);
        let installations = ServerInstallations::default();
        let listening = self
            .gateway
            .listen(|event| submit_gateway_event(&workers, &installations, event));

        let result = tokio::select! {
            result = listening => result,
            signal = tokio::signal::ctrl_c() => {
                signal?;
                tracing::info!("shutdown requested");
                Ok(())
            }
        };
        workers.shutdown().await;
        result
    }

    async fn register_commands(&self) -> Result<()> {
        let definitions = commands::definitions();
        command_registration::register_commands(
            &self.client,
            &definitions,
            &self.command_registration,
        )
        .await
    }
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
    if !workers.submit(interaction).await {
        tracing::warn!("interaction workers are closed; dropping an interaction");
    }
}
