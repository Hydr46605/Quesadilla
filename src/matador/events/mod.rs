mod interaction;

pub use interaction::{
    InteractionContextIds, InteractionEvent, InteractionKind, InteractionOptionValue,
    InteractionOptions,
};

use serde::Deserialize;

use crate::error::Result;

#[derive(Clone, Debug, PartialEq)]
pub enum GatewayEvent {
    Ready,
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
        "READY" => Ok(GatewayEvent::Ready),
        "INTERACTION" => parse_interaction_event(text),
        _ => Ok(GatewayEvent::Ignored),
    }
}

fn parse_interaction_event(text: &str) -> Result<GatewayEvent> {
    let envelope: InteractionEnvelope = serde_json::from_str(text)?;
    Ok(GatewayEvent::Interaction(Box::new(envelope.payload)))
}
