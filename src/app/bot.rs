use crate::app::commands;
use crate::app::interaction_router::InteractionRouter;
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
        let client = &self.client;
        let router = commands::interaction_router();
        let listening = self
            .gateway
            .listen(|event| respond_to_gateway_event(client, &router, event));

        tokio::select! {
            result = listening => result,
            signal = tokio::signal::ctrl_c() => {
                signal?;
                tracing::info!("shutdown requested");
                Ok(())
            }
        }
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

async fn respond_to_gateway_event(
    client: &MatadorClient,
    router: &InteractionRouter,
    event: GatewayEvent,
) {
    match event {
        GatewayEvent::Ready => tracing::info!("gateway is ready"),
        GatewayEvent::Interaction(interaction) => {
            let response = router.route(&interaction).await;
            if let Err(error) = client
                .answer_interaction(&interaction.id, &interaction.token, &response)
                .await
            {
                tracing::warn!(
                    error = %error,
                    interaction_id = %interaction.id,
                    "could not answer the interaction"
                );
            }
        }
        GatewayEvent::Ignored => {}
    }
}
