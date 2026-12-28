mod interaction;
mod ready;
mod server_lifecycle;

pub use interaction::{
    InteractionContextIds, InteractionEvent, InteractionKind, InteractionOptionValue,
    InteractionOptions,
};
pub use ready::ReadyEvent;

use serde::Deserialize;

use crate::error::Result;
use crate::matador::ids::ServerId;

#[derive(Clone, Debug, PartialEq)]
pub enum GatewayEvent {
    Ready(ReadyEvent),
    ServerCreated(ServerId),
    ServerDeleted(ServerId),
    Interaction(Box<InteractionEvent>),
    Ignored,
}

#[derive(Deserialize)]
struct GatewayEventType {
    #[serde(rename = "t")]
    event_type: String,
}

#[derive(Deserialize)]
struct InteractionEnvelope {
    #[serde(rename = "d")]
    payload: InteractionEvent,
}

pub fn parse_gateway_event(text: &str) -> Result<GatewayEvent> {
    let event_type: GatewayEventType = serde_json::from_str(text)?;
    match event_type.event_type.as_str() {
        "READY" => ready::parse_ready_event(text).map(GatewayEvent::Ready),
        "SERVER_CREATE" => server_lifecycle_event(text, GatewayEvent::ServerCreated),
        "SERVER_DELETE" => server_lifecycle_event(text, GatewayEvent::ServerDeleted),
        "INTERACTION" => parse_interaction_event(text),
        _ => Ok(GatewayEvent::Ignored),
    }
}

fn server_lifecycle_event(
    text: &str,
    event_for: impl FnOnce(ServerId) -> GatewayEvent,
) -> Result<GatewayEvent> {
    let server_id = server_lifecycle::parse_server_lifecycle_id(text)?;
    Ok(server_id.map_or(GatewayEvent::Ignored, event_for))
}

fn parse_interaction_event(text: &str) -> Result<GatewayEvent> {
    let envelope: InteractionEnvelope = serde_json::from_str(text)?;
    Ok(GatewayEvent::Interaction(Box::new(envelope.payload)))
}
