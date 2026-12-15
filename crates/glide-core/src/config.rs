//! Configuration, vendor:model spec resolution, and privacy defaults.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Config {
    pub provider: String,
    pub decider: String,
    pub max_turns: usize,
    pub fps: f32,
    pub display: usize,
    pub runs_dir: PathBuf,
    pub target_app: Option<String>,
    pub exclude_bundle_ids: Vec<String>,
    pub key_envs: HashMap<String, String>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            provider: "demo:scripted".to_string(),
            decider: "local:heuristic".to_string(),
            max_turns: 12,
            fps: 2.0,
            display: 0,
            runs_dir: PathBuf::from("runs"),
            target_app: None,
            exclude_bundle_ids: Vec::new(),
            key_envs: HashMap::new(),
        }
    }
}

/// Splits a `vendor:model` specification string.
pub fn split_spec(spec: &str) -> (&str, &str) {
    match spec.split_once(':') {
        Some((vendor, model)) => (vendor.trim(), model.trim()),
        None => (spec.trim(), ""),
    }
}

impl Config {
    pub fn from_toml(toml_str: &str) -> Result<Self, toml::de::Error> {
        toml::from_str(toml_str)
    }

    pub fn load_file(path: &Path) -> anyhow::Result<Self> {
        let raw = std::fs::read_to_string(path)?;
        Ok(Self::from_toml(&raw)?)
    }

    pub fn api_key_env_for(&self, vendor: &str) -> &'static str {
        match vendor {
            "openai" | "openai-realtime" | "openai-decisions" => "OPENAI_API_KEY",
            "anthropic" | "claude" => "ANTHROPIC_API_KEY",
            "gemini" | "google" | "gemini-live" => "GEMINI_API_KEY",
            "openrouter" => "OPENROUTER_API_KEY",
            _ => "",
        }
    }

    pub fn base_url_for(vendor: &str) -> &'static str {
        match vendor {
            "openai" => "https://api.openai.com/v1",
            "openrouter" => "https://openrouter.ai/api/v1",
            "ollama" => "http://127.0.0.1:11434/v1",
            "lmstudio" => "http://127.0.0.1:1234/v1",
            "vllm" => "http://127.0.0.1:8000/v1",
            "anthropic" => "https://api.anthropic.com/v1",
            "gemini" | "google" => "https://generativelanguage.googleapis.com/v1beta",
            _ => "",
        }
    }

    pub fn has_credentials(&self, spec: &str) -> bool {
        let (vendor, _) = split_spec(spec);
        if matches!(
            vendor,
            "demo" | "local" | "heuristic" | "fake" | "none" | "ollama" | "lmstudio" | "vllm"
        ) {
            return true;
        }
        if let Some(custom_env) = self.key_envs.get(vendor) {
            return std::env::var(custom_env).map(|v| !v.is_empty()).unwrap_or(false);
        }
        let env_name = self.api_key_env_for(vendor);
        !env_name.is_empty() && std::env::var(env_name).map(|v| !v.is_empty()).unwrap_or(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_vendor_and_model() {
        assert_eq!(
            split_spec("openrouter:anthropic/claude-haiku-5.5"),
            ("openrouter", "anthropic/claude-haiku-5.5")
        );
    }

    #[test]
    fn local_and_demo_require_no_api_key() {
        let cfg = Config::default();
        assert!(cfg.has_credentials("demo:scripted"));
        assert!(cfg.has_credentials("ollama:qwen2.5-vl"));
    }
}
