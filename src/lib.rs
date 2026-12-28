//! Quesadilla's commands and deployment policy for [Torero](torero).
//! [`app::commands::router`] builds the same routes for inspection and execution.
#![cfg_attr(not(test), deny(clippy::unwrap_used))]

pub mod app;
pub mod config;
pub mod error;

#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct Readme;
