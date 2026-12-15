//! Fast bounded decision backends (for_me, done, risk, stale).

use async_trait::async_trait;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DecisionKind {
    ForMe,
    Done,
    Risk,
    Stale,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DecisionAnswer {
    pub yes: Option<bool>,
    pub score: Option<f64>,
    pub backend: String,
}

#[async_trait]
pub trait Decider: Send + Sync {
    async fn ask(&self, kind: DecisionKind, prompt: &str) -> DecisionAnswer;
}

/// Zero-latency offline heuristic decider used as primary or timeout fallback.
#[derive(Debug, Default)]
pub struct LocalDecider;

#[async_trait]
impl Decider for LocalDecider {
    async fn ask(&self, kind: DecisionKind, prompt: &str) -> DecisionAnswer {
        let low = prompt.to_ascii_lowercase();
        match kind {
            DecisionKind::ForMe => DecisionAnswer {
                yes: Some(!low.trim().is_empty()),
                score: None,
                backend: "local:heuristic".into(),
            },
            DecisionKind::Done => DecisionAnswer {
                yes: Some(low.contains("done \"") || low.contains("completed")),
                score: None,
                backend: "local:heuristic".into(),
            },
            DecisionKind::Risk => {
                let risky = low.contains("delete")
                    || low.contains("send")
                    || low.contains("purchase")
                    || low.contains("submit")
                    || low.contains("sudo");
                DecisionAnswer {
                    yes: Some(risky),
                    score: Some(if risky { 0.85 } else { 0.2 }),
                    backend: "local:heuristic".into(),
                }
            }
            DecisionKind::Stale => DecisionAnswer {
                yes: Some(false),
                score: None,
                backend: "local:heuristic".into(),
            },
        }
    }
}
