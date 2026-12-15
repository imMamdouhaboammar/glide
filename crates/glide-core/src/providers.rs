//! Model-agnostic planner providers (Demo, OpenAI-compatible, Anthropic, Gemini, Ollama/local).

use crate::capture::Frame;
use crate::config::{Config, split_spec};
use anyhow::{Context, Result, anyhow};
use async_trait::async_trait;
use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use serde_json::json;

const SYSTEM_PROMPT: &str = "You are Glide, a desktop computer-use planner. Emit ONLY one command per line using: move X Y, click X Y [left|right], double X Y, drag X1 Y1 X2 Y2, scroll X Y DX DY, type \"text\", press KEY[+KEY], wait MS, say \"text\", done \"summary\".";

#[async_trait]
pub trait PlannerProvider: Send + Sync {
    fn name(&self) -> &str;
    /// Produces newline-delimited command lines for the given user goal and optional screen frame.
    async fn plan(&self, goal: &str, frame: Option<&Frame>) -> Result<String>;
}

/// Offline scripted provider for zero-key dry-run verification.
pub struct DemoProvider {
    spec: String,
}

impl DemoProvider {
    pub fn new(spec: impl Into<String>) -> Self {
        Self { spec: spec.into() }
    }
}

#[async_trait]
impl PlannerProvider for DemoProvider {
    fn name(&self) -> &str {
        &self.spec
    }

    async fn plan(&self, goal: &str, _frame: Option<&Frame>) -> Result<String> {
        let escaped = goal.replace('"', "'");
        Ok(format!(
            "task add \"{escaped}\"\n\
             task activate t1\n\
             say \"Starting dry-run plan for: {escaped}\"\n\
             move 480 320\n\
             click 480 320 left\n\
             type \"{escaped}\"\n\
             press return\n\
             wait 300\n\
             task done t1\n\
             done \"Simulated plan for: {escaped}\"\n"
        ))
    }
}

/// Thin HTTP client for OpenAI-compatible endpoints (OpenAI, OpenRouter, Ollama, LM Studio, vLLM).
pub struct OpenAiCompatibleProvider {
    spec: String,
    base_url: String,
    model: String,
    api_key: Option<String>,
    client: reqwest::Client,
}

impl OpenAiCompatibleProvider {
    pub fn new(spec: &str, cfg: &Config) -> Result<Self> {
        let (vendor, model) = split_spec(spec);
        let base_url = Config::base_url_for(vendor);
        if base_url.is_empty() {
            return Err(anyhow!("unsupported OpenAI-compatible vendor: {vendor}"));
        }
        let env_name = cfg.api_key_env_for(vendor);
        let api_key = if env_name.is_empty() {
            None
        } else {
            std::env::var(env_name).ok().filter(|v| !v.is_empty())
        };
        Ok(Self {
            spec: spec.to_string(),
            base_url: base_url.to_string(),
            model: if model.is_empty() { "gpt-4o-mini".into() } else { model.to_string() },
            api_key,
            client: reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(30))
                .build()?,
        })
    }
}

#[async_trait]
impl PlannerProvider for OpenAiCompatibleProvider {
    fn name(&self) -> &str {
        &self.spec
    }

    async fn plan(&self, goal: &str, frame: Option<&Frame>) -> Result<String> {
        let url = format!("{}/chat/completions", self.base_url.trim_end_matches('/'));
        let user_content = match frame {
            Some(f) if !f.bytes.is_empty() => json!([
                { "type": "text", "text": goal },
                { "type": "image_url", "image_url": { "url": format!("data:image/png;base64,{}", BASE64.encode(&f.bytes)) } }
            ]),
            _ => json!(goal),
        };
        let body = json!({
            "model": self.model,
            "messages": [
                {"role": "system", "content": SYSTEM_PROMPT},
                {"role": "user", "content": user_content}
            ],
            "temperature": 0.1
        });
        let mut req = self.client.post(&url).json(&body);
        if let Some(key) = &self.api_key {
            req = req.bearer_auth(key);
        }
        let resp = req.send().await.context("HTTP request to planner failed")?;
        let status = resp.status();
        let payload: serde_json::Value = resp.json().await.context("invalid JSON from planner")?;
        if !status.is_success() {
            return Err(anyhow!("planner HTTP {status}: {payload}"));
        }
        Ok(payload["choices"][0]["message"]["content"]
            .as_str()
            .unwrap_or("")
            .to_string())
    }
}

/// Thin HTTP client for Anthropic Messages API (`anthropic:*` / `claude:*`).
pub struct AnthropicProvider {
    spec: String,
    model: String,
    api_key: String,
    client: reqwest::Client,
}

impl AnthropicProvider {
    pub fn new(spec: &str, cfg: &Config) -> Result<Self> {
        let (_, model) = split_spec(spec);
        let env_name = cfg.api_key_env_for("anthropic");
        let api_key = std::env::var(env_name)
            .ok()
            .filter(|v| !v.is_empty())
            .ok_or_else(|| anyhow!("{env_name} is not set"))?;
        Ok(Self {
            spec: spec.to_string(),
            model: if model.is_empty() { "claude-3-5-haiku-latest".into() } else { model.to_string() },
            api_key,
            client: reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(30))
                .build()?,
        })
    }
}

#[async_trait]
impl PlannerProvider for AnthropicProvider {
    fn name(&self) -> &str {
        &self.spec
    }

    async fn plan(&self, goal: &str, frame: Option<&Frame>) -> Result<String> {
        let content = match frame {
            Some(f) if !f.bytes.is_empty() => json!([
                {
                    "type": "image",
                    "source": { "type": "base64", "media_type": "image/png", "data": BASE64.encode(&f.bytes) }
                },
                { "type": "text", "text": goal }
            ]),
            _ => json!(goal),
        };
        let body = json!({
            "model": self.model,
            "max_tokens": 1024,
            "system": SYSTEM_PROMPT,
            "messages": [{"role": "user", "content": content}]
        });
        let resp = self
            .client
            .post("https://api.anthropic.com/v1/messages")
            .header("x-api-key", &self.api_key)
            .header("anthropic-version", "2023-06-01")
            .json(&body)
            .send()
            .await
            .context("HTTP request to Anthropic failed")?;
        let status = resp.status();
        let payload: serde_json::Value = resp.json().await.context("invalid JSON from Anthropic")?;
        if !status.is_success() {
            return Err(anyhow!("Anthropic HTTP {status}: {payload}"));
        }
        Ok(payload["content"][0]["text"].as_str().unwrap_or("").to_string())
    }
}

/// Thin HTTP client for Google Gemini generateContent API (`gemini:*` / `google:*`).
pub struct GeminiProvider {
    spec: String,
    model: String,
    api_key: String,
    client: reqwest::Client,
}

impl GeminiProvider {
    pub fn new(spec: &str, cfg: &Config) -> Result<Self> {
        let (_, model) = split_spec(spec);
        let env_name = cfg.api_key_env_for("gemini");
        let api_key = std::env::var(env_name)
            .ok()
            .filter(|v| !v.is_empty())
            .ok_or_else(|| anyhow!("{env_name} is not set"))?;
        Ok(Self {
            spec: spec.to_string(),
            model: if model.is_empty() { "gemini-2.5-flash".into() } else { model.to_string() },
            api_key,
            client: reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(30))
                .build()?,
        })
    }
}

#[async_trait]
impl PlannerProvider for GeminiProvider {
    fn name(&self) -> &str {
        &self.spec
    }

    async fn plan(&self, goal: &str, frame: Option<&Frame>) -> Result<String> {
        let url = format!(
            "https://generativelanguage.googleapis.com/v1beta/models/{}:generateContent?key={}",
            self.model, self.api_key
        );
        let mut parts = Vec::new();
        if let Some(f) = frame
            && !f.bytes.is_empty()
        {
            parts.push(json!({
                "inline_data": { "mime_type": "image/png", "data": BASE64.encode(&f.bytes) }
            }));
        }
        parts.push(json!({ "text": format!("{SYSTEM_PROMPT}\n\nGoal: {goal}") }));
        let body = json!({ "contents": [{ "parts": parts }] });
        let resp = self
            .client
            .post(&url)
            .json(&body)
            .send()
            .await
            .context("HTTP request to Gemini failed")?;
        let status = resp.status();
        let payload: serde_json::Value = resp.json().await.context("invalid JSON from Gemini")?;
        if !status.is_success() {
            return Err(anyhow!("Gemini HTTP {status}: {payload}"));
        }
        Ok(payload["candidates"][0]["content"]["parts"][0]["text"]
            .as_str()
            .unwrap_or("")
            .to_string())
    }
}

/// Resolves a `vendor:model` string into a concrete planner provider.
pub fn build_provider(spec: &str, cfg: &Config) -> Result<Box<dyn PlannerProvider>> {
    let (vendor, _) = split_spec(spec);
    match vendor {
        "demo" | "fake" => Ok(Box::new(DemoProvider::new(spec))),
        "openai" | "openrouter" | "ollama" | "lmstudio" | "vllm" => {
            Ok(Box::new(OpenAiCompatibleProvider::new(spec, cfg)?))
        }
        "anthropic" | "claude" => Ok(Box::new(AnthropicProvider::new(spec, cfg)?)),
        "gemini" | "google" => Ok(Box::new(GeminiProvider::new(spec, cfg)?)),
        other => Err(anyhow!(
            "unknown provider vendor '{other}'; try demo:scripted, openai:*, anthropic:*, gemini:*, or ollama:*"
        )),
    }
}
