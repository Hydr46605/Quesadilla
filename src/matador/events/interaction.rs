use std::collections::{BTreeMap, HashSet};

use serde::{Deserialize, Deserializer};

use crate::matador::ids::{MatadorId, ServerId};
use crate::matador::interactions::InteractionToken;

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(from = "InteractionWire")]
pub struct InteractionEvent {
    pub id: MatadorId,
    pub token: InteractionToken,
    #[serde(default)]
    pub kind: Option<InteractionKind>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub options: InteractionOptions,
    #[serde(default)]
    pub values: Vec<String>,
    #[serde(default)]
    pub context: InteractionContextIds,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct InteractionContextIds {
    pub channel_id: Option<MatadorId>,
    pub server_id: Option<ServerId>,
    pub person_id: Option<MatadorId>,
    pub message_id: Option<MatadorId>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InteractionKind {
    Chat,
    Message,
    Person,
    Button,
    Menu,
    Form,
    Suggest,
    Unknown,
}

impl<'de> Deserialize<'de> for InteractionKind {
    fn deserialize<DeserializerType>(
        deserializer: DeserializerType,
    ) -> std::result::Result<Self, DeserializerType::Error>
    where
        DeserializerType: Deserializer<'de>,
    {
        let value = String::deserialize(deserializer)?;
        Ok(interaction_kind_for(&value))
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct InteractionOptions {
    values: BTreeMap<String, InteractionOptionValue>,
}

impl InteractionOptions {
    pub fn get(&self, name: &str) -> Option<&InteractionOptionValue> {
        self.values.get(name)
    }

    pub fn len(&self) -> usize {
        self.values.len()
    }

    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }
}

impl<'de> Deserialize<'de> for InteractionOptions {
    fn deserialize<DeserializerType>(
        deserializer: DeserializerType,
    ) -> std::result::Result<Self, DeserializerType::Error>
    where
        DeserializerType: Deserializer<'de>,
    {
        let value = serde_json::Value::deserialize(deserializer)?;
        parse_options(value).map_err(serde::de::Error::custom)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum InteractionOptionValue {
    Text(String),
    Number(f64),
    Flag(bool),
}

#[derive(Deserialize)]
struct InteractionWire {
    id: MatadorId,
    token: InteractionToken,
    #[serde(default)]
    kind: Option<InteractionKind>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    options: InteractionOptions,
    #[serde(default)]
    values: Vec<String>,
    #[serde(flatten)]
    context: ContextWire,
}

impl From<InteractionWire> for InteractionEvent {
    fn from(wire: InteractionWire) -> Self {
        Self {
            id: wire.id,
            token: wire.token,
            kind: wire.kind,
            name: wire.name,
            options: wire.options,
            values: wire.values,
            context: InteractionContextIds::from(wire.context),
        }
    }
}

#[derive(Default, Deserialize)]
struct ContextWire {
    channel_id: Option<serde_json::Value>,
    channel: Option<serde_json::Value>,
    server_id: Option<serde_json::Value>,
    server: Option<serde_json::Value>,
    person_id: Option<serde_json::Value>,
    person: Option<serde_json::Value>,
    user_id: Option<serde_json::Value>,
    user: Option<serde_json::Value>,
    message_id: Option<serde_json::Value>,
    message: Option<serde_json::Value>,
}

impl From<ContextWire> for InteractionContextIds {
    fn from(wire: ContextWire) -> Self {
        Self {
            channel_id: merge_id(wire.channel_id, wire.channel),
            server_id: merge_id(wire.server_id, wire.server).map(ServerId::from_matador_id),
            person_id: merge_id(wire.person_id, wire.person)
                .or_else(|| merge_id(wire.user_id, wire.user)),
            message_id: merge_id(wire.message_id, wire.message),
        }
    }
}

fn merge_id(
    direct: Option<serde_json::Value>,
    nested: Option<serde_json::Value>,
) -> Option<MatadorId> {
    direct
        .and_then(|value| id_from_context_value(&value))
        .or_else(|| nested.and_then(|value| id_from_context_value(&value)))
}

fn id_from_context_value(value: &serde_json::Value) -> Option<MatadorId> {
    match value {
        serde_json::Value::String(id) => MatadorId::parse(id).ok(),
        serde_json::Value::Object(fields) => fields
            .get("id")
            .and_then(serde_json::Value::as_str)
            .and_then(|id| MatadorId::parse(id).ok()),
        _ => None,
    }
}

fn interaction_kind_for(value: &str) -> InteractionKind {
    match value {
        "chat" => InteractionKind::Chat,
        "message" => InteractionKind::Message,
        "person" => InteractionKind::Person,
        "button" => InteractionKind::Button,
        "menu" => InteractionKind::Menu,
        "form" => InteractionKind::Form,
        "suggest" => InteractionKind::Suggest,
        _ => InteractionKind::Unknown,
    }
}

fn parse_options(value: serde_json::Value) -> std::result::Result<InteractionOptions, String> {
    match value {
        serde_json::Value::Object(entries) => parse_option_map(entries),
        serde_json::Value::Array(entries) => parse_option_entries(entries),
        serde_json::Value::Null => Ok(InteractionOptions::default()),
        _ => Err("interaction options must be an object or an array".to_owned()),
    }
}

fn parse_option_map(
    entries: serde_json::Map<String, serde_json::Value>,
) -> std::result::Result<InteractionOptions, String> {
    let mut options = InteractionOptions::default();
    for (name, value) in entries {
        insert_option(&mut options, name, value)?;
    }
    Ok(options)
}

fn parse_option_entries(
    entries: Vec<serde_json::Value>,
) -> std::result::Result<InteractionOptions, String> {
    let mut options = InteractionOptions::default();
    let mut names = HashSet::new();
    for entry in entries {
        let (name, value) = option_entry_parts(entry)?;
        if !names.insert(name.clone()) {
            return Err("interaction option names must not repeat".to_owned());
        }
        insert_option(&mut options, name, value)?;
    }
    Ok(options)
}

fn option_entry_parts(
    entry: serde_json::Value,
) -> std::result::Result<(String, serde_json::Value), String> {
    let serde_json::Value::Object(mut fields) = entry else {
        return Err("interaction option entries must be objects".to_owned());
    };
    let name_value = fields
        .remove("name")
        .or_else(|| fields.remove("id"))
        .ok_or_else(|| "interaction option entry is missing a name".to_owned())?;
    let name = option_entry_name(name_value)?;
    let value = fields
        .remove("value")
        .ok_or_else(|| "interaction option entry is missing a value".to_owned())?;
    Ok((name, value))
}

fn option_entry_name(value: serde_json::Value) -> std::result::Result<String, String> {
    match value {
        serde_json::Value::String(name) if !name.is_empty() => Ok(name),
        _ => Err("interaction option names must be non-empty strings".to_owned()),
    }
}

fn insert_option(
    options: &mut InteractionOptions,
    name: String,
    value: serde_json::Value,
) -> std::result::Result<(), String> {
    if name.is_empty() {
        return Err("interaction option names must not be empty".to_owned());
    }
    if value.is_null() {
        return Ok(());
    }
    options.values.insert(name, parse_option_value(value)?);
    Ok(())
}

fn parse_option_value(
    value: serde_json::Value,
) -> std::result::Result<InteractionOptionValue, String> {
    match value {
        serde_json::Value::String(text) => Ok(InteractionOptionValue::Text(text)),
        serde_json::Value::Bool(flag) => Ok(InteractionOptionValue::Flag(flag)),
        serde_json::Value::Number(number) => parse_option_number(number),
        _ => Err("interaction option values must be strings, numbers, or booleans".to_owned()),
    }
}

fn parse_option_number(
    number: serde_json::Number,
) -> std::result::Result<InteractionOptionValue, String> {
    number
        .as_f64()
        .map(InteractionOptionValue::Number)
        .ok_or_else(|| "interaction option numbers must be finite".to_owned())
}
