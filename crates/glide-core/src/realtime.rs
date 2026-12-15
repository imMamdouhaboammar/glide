//! Realtime multimodal session descriptors (OpenAI Realtime & Gemini Live).

use crate::config::split_spec;
use anyhow::{Result, anyhow};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RealtimeEndpoint {
    pub vendor: String,
    pub model: String,
    pub ws_url: String,
}

impl RealtimeEndpoint {
    pub fn resolve(spec: &str) -> Result<Self> {
        let (vendor, model) = split_spec(spec);
        match vendor {
            "openai-realtime" | "realtime" => {
                let m = if model.is_empty() { "gpt-realtime" } else { model };
                Ok(Self {
                    vendor: "openai-realtime".into(),
                    model: m.into(),
                    ws_url: format!("wss://api.openai.com/v1/realtime?model={m}"),
                })
            }
            "gemini-live" => {
                let m = if model.is_empty() { "gemini-2.5-flash" } else { model };
                Ok(Self {
                    vendor: "gemini-live".into(),
                    model: m.into(),
                    ws_url: "wss://generativelanguage.googleapis.com/ws/google.ai.generativelanguage.v1beta.GenerativeService.BidiGenerateContent".into(),
                })
            }
            other => Err(anyhow!("unsupported realtime provider '{other}'; use openai-realtime:<model> or gemini-live:<model>")),
        }
    }

    pub fn session_init_payload(&self, instructions: &str) -> Value {
        if self.vendor == "openai-realtime" {
            json!({
                "type": "session.update",
                "session": {
                    "modalities": ["text", "audio"],
                    "instructions": instructions,
                    "input_audio_format": "pcm16",
                    "output_audio_format": "pcm16"
                }
            })
        } else {
            json!({
                "setup": {
                    "model": format!("models/{}", self.model),
                    "generationConfig": { "responseModalities": ["TEXT"] },
                    "systemInstruction": { "parts": [{ "text": instructions }] }
                }
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_openai_and_gemini_realtime_endpoints() {
        let oa = RealtimeEndpoint::resolve("openai-realtime:gpt-realtime").unwrap();
        assert!(oa.ws_url.starts_with("wss://api.openai.com/"));

        let gm = RealtimeEndpoint::resolve("gemini-live:gemini-2.5-flash").unwrap();
        assert!(gm.ws_url.starts_with("wss://generativelanguage.googleapis.com/"));
    }
}
