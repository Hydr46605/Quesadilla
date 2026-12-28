use serde::Deserialize;

use crate::error::Result;
use crate::matador::ids::MatadorId;
use crate::matador::interactions::InteractionToken;

#[derive(Clone, Debug, PartialEq)]
pub enum GatewayEvent {
    Ready,
    Interaction(InteractionEvent),
    Ignored,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct InteractionEvent {
    pub id: MatadorId,
    pub token: InteractionToken,
    #[serde(default)]
    pub kind: Option<InteractionKind>,
    #[serde(default)]
    pub name: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InteractionKind {
    Chat,
    Message,
    Person,
    Button,
    Menu,
    Form,
    Suggest,
    Other,
}

impl<'de> Deserialize<'de> for InteractionKind {
    fn deserialize<Deserializer>(
        deserializer: Deserializer,
    ) -> std::result::Result<Self, Deserializer::Error>
    where
        Deserializer: serde::Deserializer<'de>,
    {
        let value = String::deserialize(deserializer)?;
        Ok(match value.as_str() {
            "chat" => Self::Chat,
            "message" => Self::Message,
            "person" => Self::Person,
            "button" => Self::Button,
            "menu" => Self::Menu,
            "form" => Self::Form,
            "suggest" => Self::Suggest,
            _ => Self::Other,
        })
    }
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
        "INTERACTION" => {
            let envelope: InteractionEnvelope = serde_json::from_str(text)?;
            Ok(GatewayEvent::Interaction(envelope.payload))
        }
        _ => Ok(GatewayEvent::Ignored),
    }
}
