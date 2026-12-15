//! Six-Clock local JSONL telemetry and replay formatting.

use serde::{Deserialize, Serialize};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::time::Instant;

/// Six-clock latency breakdown for a single executed or simulated action.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ActionClocks {
    pub seq: usize,
    pub verb: String,
    pub raw: String,
    pub verdict: String,
    pub obs_ms: f64,
    pub transport_ms: f64,
    pub infer_ms: f64,
    pub dispatch_ms: f64,
    pub app_ms: f64,
    pub feedback_ms: f64,
}

impl ActionClocks {
    pub fn total_ms(&self) -> f64 {
        self.obs_ms + self.transport_ms + self.infer_ms + self.dispatch_ms + self.app_ms + self.feedback_ms
    }
}

pub struct SessionClock {
    started: Instant,
}

impl Default for SessionClock {
    fn default() -> Self {
        Self {
            started: Instant::now(),
        }
    }
}

impl SessionClock {
    pub fn now_ms(&self) -> f64 {
        self.started.elapsed().as_secs_f64() * 1000.0
    }
}

/// Appends one Six-Clock record as a JSONL line.
pub fn append_jsonl(path: &Path, record: &ActionClocks) -> anyhow::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut file = OpenOptions::new().create(true).append(true).open(path)?;
    let line = serde_json::to_string(record)?;
    writeln!(file, "{line}")?;
    Ok(())
}

/// Formats Six-Clock records as an aligned CLI replay table.
pub fn format_replay_table(records: &[ActionClocks]) -> String {
    let mut out = String::from(
        "SEQ | VERB    | VERDICT |   OBS | XPORT | INFER | DISPT |   APP |  FDBK | TOTAL (ms) | COMMAND\n",
    );
    out.push_str(
        "----+---------+---------+-------+-------+-------+-------+-------+-------+------------+--------\n",
    );
    for r in records {
        out.push_str(&format!(
            "{:>3} | {:<7} | {:<7} | {:>5.1} | {:>5.1} | {:>5.1} | {:>5.1} | {:>5.1} | {:>5.1} | {:>10.1} | {}\n",
            r.seq,
            r.verb,
            r.verdict,
            r.obs_ms,
            r.transport_ms,
            r.infer_ms,
            r.dispatch_ms,
            r.app_ms,
            r.feedback_ms,
            r.total_ms(),
            r.raw
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_six_clock_table() {
        let rec = ActionClocks {
            seq: 1,
            verb: "click".into(),
            raw: "click 100 200".into(),
            verdict: "allow".into(),
            obs_ms: 4.0,
            transport_ms: 1.0,
            infer_ms: 42.0,
            dispatch_ms: 0.5,
            app_ms: 3.0,
            feedback_ms: 2.5,
        };
        let table = format_replay_table(&[rec]);
        assert!(table.contains("53.0"));
        assert!(table.contains("click 100 200"));
    }
}
