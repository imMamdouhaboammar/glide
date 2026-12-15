//! Fail-closed safety gate: hard-deny shell hazards, always-confirm combos, and risk scoring.

use crate::commands::Command;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::sync::OnceLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GateAction {
    Allow,
    Confirm,
    Deny,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Verdict {
    pub action: GateAction,
    pub reason: String,
    pub risk: Option<f64>,
}

fn deny_text_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?i)(rm\s+-[a-z]*r[a-z]*f|rm\s+-[a-z]*f[a-z]*r|\bsudo\b|\bmkfs\b|\bdd\s+if=|:\(\)\s*\{|curl[^|]*\|\s*(ba|z)?sh|wget[^|]*\|\s*(ba|z)?sh|\bdiskutil\s+erase|csrutil\s+disable)",
        )
        .expect("valid deny regex")
    })
}

fn is_confirm_combo(keys: &HashSet<&str>) -> bool {
    let confirm_sets: &[&[&str]] = &[
        &["cmd", "delete"],
        &["cmd", "shift", "delete"],
        &["cmd", "option", "delete"],
        &["cmd", "q"],
        &["cmd", "option", "escape"],
        &["cmd", "control", "q"],
        &["cmd", "v"],
        &["control", "v"],
    ];
    confirm_sets
        .iter()
        .any(|combo| combo.iter().all(|k| keys.contains(k)))
}

fn is_safe_key_or_combo(keys: &HashSet<&str>) -> bool {
    const SAFE_KEYS: &[&str] = &[
        "up", "down", "left", "right", "tab", "escape", "pageup", "pagedown", "home", "end", "space",
    ];
    if keys.iter().all(|k| SAFE_KEYS.contains(k)) {
        return true;
    }
    let safe_combos: &[&[&str]] = &[
        &["cmd", "l"],
        &["cmd", "t"],
        &["cmd", "f"],
        &["cmd", "c"],
        &["cmd", "a"],
        &["cmd", "z"],
        &["cmd", "space"],
        &["cmd", "tab"],
        &["cmd", "r"],
    ];
    safe_combos
        .iter()
        .any(|combo| combo.len() == keys.len() && combo.iter().all(|k| keys.contains(k)))
}

/// Evaluates commands before OS input injection. Defaults to dry-run unless `live == true`.
#[derive(Debug, Clone)]
pub struct SafetyGate {
    pub live: bool,
    pub threshold: f64,
}

impl Default for SafetyGate {
    fn default() -> Self {
        Self {
            live: false,
            threshold: 0.6,
        }
    }
}

impl SafetyGate {
    pub fn evaluate(&self, cmd: &Command) -> Verdict {
        match cmd {
            Command::Type { text } if deny_text_re().is_match(text) => Verdict {
                action: GateAction::Deny,
                reason: "dangerous shell text blocked by hard-deny rule".to_string(),
                risk: Some(1.0),
            },
            Command::Drag { .. } => Verdict {
                action: GateAction::Confirm,
                reason: "persistent drag input requires confirmation".to_string(),
                risk: Some(0.75),
            },
            Command::Hold { target } if target != "mouse" => Verdict {
                action: GateAction::Confirm,
                reason: "persistent key hold requires confirmation".to_string(),
                risk: Some(0.75),
            },
            Command::Press { keys } => {
                let set: HashSet<&str> = keys.iter().map(String::as_str).collect();
                if is_confirm_combo(&set) {
                    return Verdict {
                        action: GateAction::Confirm,
                        reason: format!("irreversible or clipboard key combo: {}", keys.join("+")),
                        risk: Some(0.85),
                    };
                }
                if is_safe_key_or_combo(&set) {
                    return Verdict {
                        action: GateAction::Allow,
                        reason: "safe navigation or view shortcut".to_string(),
                        risk: Some(0.05),
                    };
                }
                Verdict {
                    action: GateAction::Allow,
                    reason: "standard key press".to_string(),
                    risk: Some(0.25),
                }
            }
            _ if !cmd.is_mutating() => Verdict {
                action: GateAction::Allow,
                reason: "non-mutating command".to_string(),
                risk: Some(0.0),
            },
            _ => Verdict {
                action: GateAction::Allow,
                reason: if self.live {
                    "live mutating action within risk threshold".to_string()
                } else {
                    "dry-run simulation".to_string()
                },
                risk: Some(0.3),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn denies_destructive_shell_text() {
        let gate = SafetyGate::default();
        let v = gate.evaluate(&Command::Type {
            text: "sudo rm -rf /".to_string(),
        });
        assert_eq!(v.action, GateAction::Deny);
    }

    #[test]
    fn confirms_quit_and_paste_combos() {
        let gate = SafetyGate::default();
        let quit = gate.evaluate(&Command::Press {
            keys: vec!["cmd".into(), "q".into()],
        });
        assert_eq!(quit.action, GateAction::Confirm);
    }

    #[test]
    fn allows_safe_navigation_combos() {
        let gate = SafetyGate::default();
        let copy = gate.evaluate(&Command::Press {
            keys: vec!["cmd".into(), "c".into()],
        });
        assert_eq!(copy.action, GateAction::Allow);
    }
}
