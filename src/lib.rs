//! Quesadilla's command runtime and its unofficial, bot-only Matador client.
//!
//! Use [`app::commands::CommandCatalog`] to bind commands to handlers.
//! [`matador::client::MatadorClient`] owns REST and [`matador::gateway::MatadorGateway`]
//! owns the event stream. Neither one stores application state across restarts.
#![cfg_attr(not(test), deny(clippy::unwrap_used))]

pub mod app;
pub mod config;
pub mod error;
pub mod matador;

#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct Readme;
