//! Audio WAV/PCM16 reader, RMS voice-activity detection (VAD), and STT providers.

use anyhow::{Context, Result, anyhow};
use async_trait::async_trait;
use reqwest::multipart;
use std::path::Path;

/// Decoded PCM16 mono audio buffer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioBuffer {
    pub sample_rate: u32,
    pub samples: Vec<i16>,
}

impl AudioBuffer {
    /// Computes normalized RMS energy in [0.0, 1.0].
    pub fn rms_energy(&self) -> f64 {
        if self.samples.is_empty() {
            return 0.0;
        }
        let sum_sq: f64 = self
            .samples
            .iter()
            .map(|&s| {
                let norm = s as f64 / i16::MAX as f64;
                norm * norm
            })
            .sum();
        (sum_sq / self.samples.len() as f64).sqrt()
    }

    /// Returns true if audio energy exceeds the silence threshold.
    pub fn has_speech(&self, threshold: f64) -> bool {
        self.rms_energy() >= threshold
    }

    /// Duration in milliseconds.
    pub fn duration_ms(&self) -> u64 {
        if self.sample_rate == 0 {
            return 0;
        }
        (self.samples.len() as u64 * 1000) / self.sample_rate as u64
    }
}

/// Reads an uncompressed 16-bit PCM WAV file (mono or stereo, downmixed to mono).
pub fn read_wav_pcm16(path: &Path) -> Result<AudioBuffer> {
    let bytes = std::fs::read(path).with_context(|| format!("failed to read {}", path.display()))?;
    if bytes.len() < 44 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err(anyhow!("invalid WAV header in {}", path.display()));
    }

    let mut pos = 12usize;
    let mut channels = 1u16;
    let mut sample_rate = 16_000u32;
    let mut pcm_data: Option<&[u8]> = None;

    while pos + 8 <= bytes.len() {
        let chunk_id = &bytes[pos..pos + 4];
        let chunk_size = u32::from_le_bytes(bytes[pos + 4..pos + 8].try_into()?) as usize;
        let data_start = pos + 8;
        let data_end = data_start.saturating_add(chunk_size).min(bytes.len());

        if chunk_id == b"fmt " && chunk_size >= 16 && data_start + 16 <= bytes.len() {
            let fmt = u16::from_le_bytes(bytes[data_start..data_start + 2].try_into()?);
            if fmt != 1 {
                return Err(anyhow!("unsupported WAV format {fmt}; expected PCM (1)"));
            }
            channels = u16::from_le_bytes(bytes[data_start + 2..data_start + 4].try_into()?);
            sample_rate = u32::from_le_bytes(bytes[data_start + 4..data_start + 8].try_into()?);
            let bits_per_sample = u16::from_le_bytes(bytes[data_start + 14..data_start + 16].try_into()?);
            if bits_per_sample != 16 {
                return Err(anyhow!("unsupported WAV bit depth {bits_per_sample}; expected 16-bit"));
            }
        } else if chunk_id == b"data" {
            pcm_data = Some(&bytes[data_start..data_end]);
            break;
        }

        pos = data_end + (chunk_size % 2);
    }

    let raw = pcm_data.ok_or_else(|| anyhow!("missing WAV data chunk"))?;
    let frame_bytes = 2 * channels.max(1) as usize;
    let mut samples = Vec::with_capacity(raw.len() / frame_bytes);

    for frame in raw.chunks_exact(frame_bytes) {
        let mut acc = 0i32;
        for ch in 0..channels.max(1) as usize {
            let s = i16::from_le_bytes([frame[ch * 2], frame[ch * 2 + 1]]) as i32;
            acc += s;
        }
        samples.push((acc / channels.max(1) as i32) as i16);
    }

    Ok(AudioBuffer { sample_rate, samples })
}

#[async_trait]
pub trait SttProvider: Send + Sync {
    fn name(&self) -> &str;
    async fn transcribe(&self, wav_path: &Path) -> Result<String>;
}

/// Offline deterministic STT for tests and zero-key demo runs.
pub struct DemoStt;

#[async_trait]
impl SttProvider for DemoStt {
    fn name(&self) -> &str {
        "demo:stt"
    }

    async fn transcribe(&self, wav_path: &Path) -> Result<String> {
        let buf = read_wav_pcm16(wav_path)?;
        if !buf.has_speech(0.005) {
            return Ok(String::new());
        }
        Ok(format!(
            "open notes and summarize {} ms voice clip",
            buf.duration_ms()
        ))
    }
}

/// OpenAI Whisper HTTP transcription backend (`OPENAI_API_KEY`).
pub struct OpenAiWhisperStt {
    api_key: String,
    model: String,
    client: reqwest::Client,
}

impl OpenAiWhisperStt {
    pub fn from_env(model: &str) -> Result<Self> {
        let api_key = std::env::var("OPENAI_API_KEY")
            .ok()
            .filter(|v| !v.is_empty())
            .ok_or_else(|| anyhow!("OPENAI_API_KEY is not set for Whisper STT"))?;
        Ok(Self {
            api_key,
            model: if model.is_empty() { "whisper-1".into() } else { model.to_string() },
            client: reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(30))
                .build()?,
        })
    }
}

#[async_trait]
impl SttProvider for OpenAiWhisperStt {
    fn name(&self) -> &str {
        "openai:whisper"
    }

    async fn transcribe(&self, wav_path: &Path) -> Result<String> {
        let bytes = std::fs::read(wav_path)?;
        let file_name = wav_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("audio.wav")
            .to_string();
        let part = multipart::Part::bytes(bytes)
            .file_name(file_name)
            .mime_str("audio/wav")?;
        let form = multipart::Form::new()
            .text("model", self.model.clone())
            .part("file", part);

        let resp = self
            .client
            .post("https://api.openai.com/v1/audio/transcriptions")
            .bearer_auth(&self.api_key)
            .multipart(form)
            .send()
            .await
            .context("Whisper STT request failed")?;
        let status = resp.status();
        let payload: serde_json::Value = resp.json().await?;
        if !status.is_success() {
            return Err(anyhow!("Whisper HTTP {status}: {payload}"));
        }
        Ok(payload["text"].as_str().unwrap_or("").trim().to_string())
    }
}

pub fn build_stt(spec: &str) -> Result<Box<dyn SttProvider>> {
    match spec.split_once(':') {
        Some(("openai", model)) => Ok(Box::new(OpenAiWhisperStt::from_env(model)?)),
        Some(("demo", _)) | None if spec == "demo" || spec.is_empty() => Ok(Box::new(DemoStt)),
        _ => Err(anyhow!("unsupported STT spec '{spec}'; try demo or openai:whisper-1")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_test_wav(path: &Path, samples: &[i16]) {
        let data_len = (samples.len() * 2) as u32;
        let riff_len = 36 + data_len;
        let mut buf = Vec::with_capacity(44 + data_len as usize);
        buf.extend_from_slice(b"RIFF");
        buf.extend_from_slice(&riff_len.to_le_bytes());
        buf.extend_from_slice(b"WAVEfmt ");
        buf.extend_from_slice(&16u32.to_le_bytes());
        buf.extend_from_slice(&1u16.to_le_bytes());
        buf.extend_from_slice(&1u16.to_le_bytes());
        buf.extend_from_slice(&16_000u32.to_le_bytes());
        buf.extend_from_slice(&32_000u32.to_le_bytes());
        buf.extend_from_slice(&2u16.to_le_bytes());
        buf.extend_from_slice(&16u16.to_le_bytes());
        buf.extend_from_slice(b"data");
        buf.extend_from_slice(&data_len.to_le_bytes());
        for s in samples {
            buf.extend_from_slice(&s.to_le_bytes());
        }
        std::fs::write(path, buf).expect("write test wav");
    }

    #[test]
    fn detects_speech_vs_silence_in_wav() {
        let dir = std::env::temp_dir();
        let silent_path = dir.join("glide_silent_test.wav");
        let loud_path = dir.join("glide_loud_test.wav");

        write_test_wav(&silent_path, &[0i16; 1600]);
        write_test_wav(&loud_path, &[4000i16; 1600]);

        let silent = read_wav_pcm16(&silent_path).unwrap();
        let loud = read_wav_pcm16(&loud_path).unwrap();

        assert!(!silent.has_speech(0.01));
        assert!(loud.has_speech(0.01));
        assert_eq!(loud.duration_ms(), 100);

        let _ = std::fs::remove_file(silent_path);
        let _ = std::fs::remove_file(loud_path);
    }
}
