//! Line-command grammar, incremental streaming parser, and validation.

use regex::Regex;
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

pub const MAX_WAIT_MS: u64 = 10_000;
pub const MAX_TYPE_CHARS: usize = 2_000;
pub const MAX_POINT_CHARS: usize = 200;

/// Parsed computer-use action emitted by a planner model.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "verb", rename_all = "snake_case")]
pub enum Command {
    Move { x: i32, y: i32 },
    Click { x: i32, y: i32, button: MouseButton, count: u8 },
    Double { x: i32, y: i32 },
    Drag { x1: i32, y1: i32, x2: i32, y2: i32 },
    Scroll { x: i32, y: i32, dx: i32, dy: i32 },
    Type { text: String },
    Press { keys: Vec<String> },
    Hold { target: String },
    Release { target: String },
    Wait { ms: u64 },
    Inspect { x: i32, y: i32, w: i32, h: i32 },
    Say { text: String },
    Done { summary: String },
    TaskAdd { title: String },
    TaskActivate { id: String },
    TaskDone { id: String },
    Note { text: String },
    Point { description: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MouseButton {
    Left,
    Right,
    Middle,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParsedLine {
    pub command: Command,
    pub raw: String,
    pub index: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RejectedLine {
    pub raw: String,
    pub reason: String,
    pub index: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LineOutcome {
    Parsed(ParsedLine),
    Rejected(RejectedLine),
    Prose,
}

impl Command {
    /// Returns true if this command mutates external desktop state.
    pub fn is_mutating(&self) -> bool {
        matches!(
            self,
            Self::Click { .. }
                | Self::Double { .. }
                | Self::Drag { .. }
                | Self::Scroll { .. }
                | Self::Type { .. }
                | Self::Press { .. }
                | Self::Hold { .. }
        )
    }

    pub fn verb_name(&self) -> &'static str {
        match self {
            Self::Move { .. } => "move",
            Self::Click { .. } => "click",
            Self::Double { .. } => "double",
            Self::Drag { .. } => "drag",
            Self::Scroll { .. } => "scroll",
            Self::Type { .. } => "type",
            Self::Press { .. } => "press",
            Self::Hold { .. } => "hold",
            Self::Release { .. } => "release",
            Self::Wait { .. } => "wait",
            Self::Inspect { .. } => "inspect",
            Self::Say { .. } => "say",
            Self::Done { .. } => "done",
            Self::TaskAdd { .. } | Self::TaskActivate { .. } | Self::TaskDone { .. } => "task",
            Self::Note { .. } => "note",
            Self::Point { .. } => "point",
        }
    }
}

fn prefix_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^\s*(?:[-*•>]+\s*|\d+[.)]\s+|`+)*").expect("valid prefix regex"))
}

fn call_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^([A-Za-z_]+)\((.*)\)\s*;?$").expect("valid call regex"))
}

fn normalize_smart_quotes(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '“' | '”' | '„' => '"',
            '‘' | '’' => '\'',
            _ => c,
        })
        .collect()
}

fn clean_line(raw: &str) -> String {
    let normalized = normalize_smart_quotes(raw);
    let trimmed = normalized.trim();
    let no_prefix = prefix_re().replace(trimmed, "");
    let stripped = no_prefix.trim_end_matches('`').trim();
    if let Some(caps) = call_re().captures(stripped) {
        format!("{} {}", &caps[1], &caps[2])
    } else {
        stripped.to_string()
    }
}

fn unquote(text: &str) -> String {
    let s = text.trim();
    if s.len() >= 2 && ((s.starts_with('"') && s.ends_with('"')) || (s.starts_with('\'') && s.ends_with('\''))) {
        let inner = &s[1..s.len() - 1];
        let mut out = String::with_capacity(inner.len());
        let mut chars = inner.chars();
        while let Some(c) = chars.next() {
            if c == '\\' {
                match chars.next() {
                    Some('n') => out.push('\n'),
                    Some('t') => out.push('\t'),
                    Some('"') => out.push('"'),
                    Some('\'') => out.push('\''),
                    Some('\\') => out.push('\\'),
                    Some(other) => {
                        out.push('\\');
                        out.push(other);
                    }
                    None => out.push('\\'),
                }
            } else {
                out.push(c);
            }
        }
        return out;
    }
    s.to_string()
}

fn parse_coords(tokens: &[&str], count: usize) -> Option<Vec<i32>> {
    if tokens.len() < count {
        return None;
    }
    let mut out = Vec::with_capacity(count);
    for tok in &tokens[..count] {
        let cleaned = tok.trim_end_matches(',');
        let val: f64 = cleaned.parse().ok()?;
        if !val.is_finite() || val < (i32::MIN as f64) || val > (i32::MAX as f64) {
            return None;
        }
        out.push(val.round() as i32);
    }
    Some(out)
}

fn canonical_verb(raw_verb: &str) -> Option<&'static str> {
    match raw_verb.to_ascii_lowercase().as_str() {
        "move" | "mouse_move" | "hover" => Some("move"),
        "click" | "rightclick" | "right_click" => Some("click"),
        "double" | "doubleclick" | "double_click" | "dblclick" => Some("double"),
        "drag" => Some("drag"),
        "scroll" => Some("scroll"),
        "type" | "write" => Some("type"),
        "press" | "key" | "hotkey" | "keypress" => Some("press"),
        "hold" => Some("hold"),
        "release" => Some("release"),
        "wait" | "sleep" => Some("wait"),
        "inspect" => Some("inspect"),
        "say" => Some("say"),
        "done" | "finish" => Some("done"),
        "task" => Some("task"),
        "note" => Some("note"),
        "point" => Some("point"),
        _ => None,
    }
}

fn normalize_key_name(key: &str) -> String {
    match key.trim().to_ascii_lowercase().as_str() {
        "command" | "super" | "meta" => "cmd".to_string(),
        "ctrl" => "control".to_string(),
        "alt" | "opt" => "option".to_string(),
        "esc" => "escape".to_string(),
        "enter" => "return".to_string(),
        "del" | "backspace" => "delete".to_string(),
        other => other.to_string(),
    }
}

/// Parses a single line of model output into a Command, RejectedLine, or Prose.
pub fn parse_line(raw: &str, index: usize) -> LineOutcome {
    let cleaned = clean_line(raw);
    if cleaned.is_empty() || cleaned.starts_with("```") {
        return LineOutcome::Prose;
    }

    let mut parts = cleaned.splitn(2, char::is_whitespace);
    let raw_verb = parts.next().unwrap_or("");
    let rest = parts.next().unwrap_or("").trim();

    let Some(verb) = canonical_verb(raw_verb) else {
        return LineOutcome::Prose;
    };

    let reject = |reason: &str| {
        LineOutcome::Rejected(RejectedLine {
            raw: cleaned.clone(),
            reason: reason.to_string(),
            index,
        })
    };

    let tokens: Vec<&str> = rest
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter(|s| !s.is_empty())
        .collect();

    let cmd = match verb {
        "move" => {
            let Some(nums) = parse_coords(&tokens, 2) else {
                return reject("move requires X Y");
            };
            Command::Move { x: nums[0], y: nums[1] }
        }
        "double" => {
            let Some(nums) = parse_coords(&tokens, 2) else {
                return reject("double requires X Y");
            };
            Command::Double { x: nums[0], y: nums[1] }
        }
        "click" => {
            let Some(nums) = parse_coords(&tokens, 2) else {
                return reject("click requires X Y");
            };
            let mut button = if raw_verb.to_ascii_lowercase().contains("right") {
                MouseButton::Right
            } else {
                MouseButton::Left
            };
            let mut count = 1u8;
            for tok in &tokens[2..] {
                match tok.to_ascii_lowercase().as_str() {
                    "left" => button = MouseButton::Left,
                    "right" => button = MouseButton::Right,
                    "middle" => button = MouseButton::Middle,
                    s if s.starts_with('x') => {
                        if let Ok(n) = s[1..].parse::<u8>() {
                            count = n.clamp(1, 3);
                        }
                    }
                    _ => {}
                }
            }
            Command::Click { x: nums[0], y: nums[1], button, count }
        }
        "drag" => {
            let Some(nums) = parse_coords(&tokens, 4) else {
                return reject("drag requires X1 Y1 X2 Y2");
            };
            Command::Drag { x1: nums[0], y1: nums[1], x2: nums[2], y2: nums[3] }
        }
        "scroll" => {
            let Some(nums) = parse_coords(&tokens, 4) else {
                return reject("scroll requires X Y DX DY");
            };
            Command::Scroll { x: nums[0], y: nums[1], dx: nums[2], dy: nums[3] }
        }
        "inspect" => {
            let Some(nums) = parse_coords(&tokens, 4) else {
                return reject("inspect requires X Y W H");
            };
            if nums[2] <= 0 || nums[3] <= 0 {
                return reject("inspect W and H must be positive");
            }
            Command::Inspect { x: nums[0], y: nums[1], w: nums[2], h: nums[3] }
        }
        "type" => {
            let text = unquote(rest);
            if text.is_empty() {
                return reject("type requires non-empty text");
            }
            if text.chars().count() > MAX_TYPE_CHARS {
                return reject("type text exceeds MAX_TYPE_CHARS");
            }
            Command::Type { text }
        }
        "say" => Command::Say { text: unquote(rest) },
        "done" => Command::Done { summary: unquote(rest) },
        "note" => Command::Note { text: unquote(rest) },
        "point" => {
            let desc = unquote(rest);
            if desc.is_empty() || desc.chars().count() > MAX_POINT_CHARS {
                return reject("point description must be 1..=200 chars");
            }
            Command::Point { description: desc }
        }
        "press" => {
            if rest.is_empty() {
                return reject("press requires KEY[+KEY]");
            }
            let keys: Vec<String> = rest
                .split('+')
                .map(normalize_key_name)
                .filter(|k| !k.is_empty())
                .collect();
            if keys.is_empty() {
                return reject("press requires at least one key");
            }
            Command::Press { keys }
        }
        "hold" => {
            if rest.is_empty() {
                return reject("hold requires target");
            }
            Command::Hold { target: rest.to_ascii_lowercase() }
        }
        "release" => {
            if rest.is_empty() {
                return reject("release requires target");
            }
            Command::Release { target: rest.to_ascii_lowercase() }
        }
        "wait" => {
            let Some(ms_tok) = tokens.first() else {
                return reject("wait requires MS");
            };
            let Ok(ms) = ms_tok.parse::<u64>() else {
                return reject("wait MS must be an integer");
            };
            Command::Wait { ms: ms.min(MAX_WAIT_MS) }
        }
        "task" => {
            let mut sub = rest.splitn(2, char::is_whitespace);
            let op = sub.next().unwrap_or("").to_ascii_lowercase();
            let arg = unquote(sub.next().unwrap_or(""));
            match op.as_str() {
                "add" if !arg.is_empty() => Command::TaskAdd { title: arg },
                "activate" if !arg.is_empty() => Command::TaskActivate { id: arg },
                "done" if !arg.is_empty() => Command::TaskDone { id: arg },
                _ => return reject("task requires add|activate|done <arg>"),
            }
        }
        _ => return LineOutcome::Prose,
    };

    LineOutcome::Parsed(ParsedLine {
        command: cmd,
        raw: cleaned,
        index,
    })
}

/// Incremental streaming parser that emits commands as soon as each newline arrives.
#[derive(Default)]
pub struct LineParser {
    buffer: String,
    index: usize,
    pub prose: Vec<String>,
}

impl LineParser {
    pub fn push_chunk(&mut self, chunk: &str) -> Vec<LineOutcome> {
        self.buffer.push_str(chunk);
        let mut results = Vec::new();
        while let Some(pos) = self.buffer.find('\n') {
            let line = self.buffer[..pos].to_string();
            self.buffer.drain(..=pos);
            let outcome = parse_line(&line, self.index);
            if matches!(outcome, LineOutcome::Prose) && !line.trim().is_empty() {
                self.prose.push(line);
            }
            self.index += 1;
            results.push(outcome);
        }
        results
    }

    pub fn flush(&mut self) -> Option<LineOutcome> {
        if self.buffer.trim().is_empty() {
            self.buffer.clear();
            return None;
        }
        let line = std::mem::take(&mut self.buffer);
        let outcome = parse_line(&line, self.index);
        self.index += 1;
        Some(outcome)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_lenient_click_and_aliases() {
        let out = parse_line("- `click(420.4, 180.7)`", 0);
        assert_eq!(
            out,
            LineOutcome::Parsed(ParsedLine {
                command: Command::Click {
                    x: 420,
                    y: 181,
                    button: MouseButton::Left,
                    count: 1,
                },
                raw: "click 420.4, 180.7".to_string(),
                index: 0,
            })
        );
    }

    #[test]
    fn streams_lines_on_newline() {
        let mut p = LineParser::default();
        assert!(p.push_chunk("click 10 ").is_empty());
        let res = p.push_chunk("20\ntype “hello”\n");
        assert_eq!(res.len(), 2);
        assert!(matches!(res[0], LineOutcome::Parsed(_)));
        assert!(matches!(res[1], LineOutcome::Parsed(_)));
    }

    #[test]
    fn rejects_invalid_inspect_dimensions() {
        let out = parse_line("inspect 10 20 0 100", 3);
        assert!(matches!(out, LineOutcome::Rejected(_)));
    }
}
