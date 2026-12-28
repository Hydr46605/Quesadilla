// Exported family types keep the Matador prefix because bare Id, Client, and Gateway collide with standard or transport vocabulary.
pub mod client;
pub mod commands;
pub mod components;
pub mod events;
pub mod gateway;
pub mod gateway_shard;
mod gateway_state;
pub mod ids;
pub mod interactions;
pub mod messages;
pub(crate) mod origin;
mod rate_limit;
mod response;
pub mod token;
