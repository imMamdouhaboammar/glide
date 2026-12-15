//! Core engine for Glide: an open-source, model-agnostic Rust computer-use agent.

#![warn(clippy::all)]

pub mod audio;
pub mod ax;
pub mod capture;
pub mod commands;
pub mod config;
pub mod decide;
pub mod executor;
pub mod privacy;
pub mod providers;
pub mod realtime;
pub mod safety;
pub mod tasks;
pub mod telemetry;
