use crate::app::commands;
use crate::app::interaction_workers::InteractionWorkers;
use std::sync::Arc;

use crate::error::Result;
use crate::matador::client::MatadorClient;
use crate::matador::events::GatewayEvent;
use crate::matador::gateway::MatadorGateway;
use crate::matador::ids::MatadorId;

pub struct Bot {
    client: MatadorClient,
    gateway: MatadorGateway,
    test_server_id: Option<MatadorId>,
}

impl Bot {
    pub fn new(
        client: MatadorClient,
        gateway: MatadorGateway,
        test_server_id: Option<MatadorId>,
    ) -> Self {
        Self {
            client,
            gateway,
            test_server_id,
        }
    }

    pub async fn run(self) -> Result<()> {
        self.register_commands().await?;
        let router = Arc::new(commands::interaction_router());
        let workers = InteractionWorkers::new(self.client.clone(), router);
        let listening = self
            .gateway
            .listen(|event| submit_gateway_event(&workers, event));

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
        let application = self.client.fetch_bot_application().await?;
        let definitions = commands::definitions();
        self.client
            .replace_commands(&application.id, &definitions, self.test_server_id.as_ref())
            .await?;
        tracing::info!(
            command_count = definitions.len(),
            server_scoped = self.test_server_id.is_some(),
            "registered Matador commands"
        );
        Ok(())
    }
}

async fn submit_gateway_event(workers: &InteractionWorkers, event: GatewayEvent) {
    match event {
        GatewayEvent::Ready => tracing::info!("gateway is ready"),
        GatewayEvent::Interaction(interaction) => {
            if !workers.submit(interaction).await {
                tracing::warn!("interaction workers are closed; dropping an interaction");
            }
        }
        GatewayEvent::Ignored => {}
    }
}
