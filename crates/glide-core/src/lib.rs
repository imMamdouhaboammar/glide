//! Core engine for Glide: an open-source, model-agnostic Rust computer-use agent.

#![warn(clippy::all)]

pub mod audio;
pub mod capture;
pub mod commands;
pub mod config;
pub mod decide;
pub mod executor;
pub mod providers;
pub mod safety;
pub mod tasks;
pub mod telemetry;
