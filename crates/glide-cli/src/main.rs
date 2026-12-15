//! Glide CLI: doctor, run, replay, bench, serve, and mcp.

#![warn(clippy::all)]

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use futures_util::{SinkExt, StreamExt};
use glide_core::audio::build_stt;
use glide_core::ax::active_displays;
use glide_core::capture::{Frame, FrameGate, FrameRing};
use glide_core::commands::{LineOutcome, LineParser};
use glide_core::config::Config;
use glide_core::decide::{Decider, DecisionKind, LocalDecider};
use glide_core::executor::{
    Executor, KillSwitch, MacOsExecutor, RecordingExecutor, capture_screen_png, check_permissions,
};
use glide_core::providers::build_provider;
use glide_core::safety::{GateAction, SafetyGate};
use glide_core::tasks::TaskStore;
use glide_core::telemetry::{ActionClocks, SessionClock, append_jsonl, format_replay_table};
use serde_json::{Value, json};
use std::fs;
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use tokio::net::TcpListener;
use tokio_tungstenite::accept_async;
use tokio_tungstenite::tungstenite::Message as WsMessage;

#[derive(Parser)]
#[command(name = "glide", version, about = "Open-source Rust voice-and-screen computer-use agent")]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Check system capabilities, macOS permissions, and API key availability (names only).
    Doctor {
        #[arg(long, default_value = "demo:scripted")]
        provider: String,
    },
    /// Plan and simulate/execute a task (dry-run by default).
    Run {
        #[arg(long)]
        text: Option<String>,
        #[arg(long)]
        voice_file: Option<PathBuf>,
        #[arg(long, default_value = "demo")]
        stt: String,
        #[arg(long, default_value = "demo:scripted")]
        provider: String,
        #[arg(long, default_value_t = false)]
        live: bool,
        #[arg(long, default_value_t = false)]
        capture: bool,
        #[arg(long, default_value = "runs/latest.jsonl")]
        log: PathBuf,
    },
    /// Print Six-Clock latency table from a JSONL telemetry file.
    Replay {
        #[arg(default_value = "runs/latest.jsonl")]
        path: PathBuf,
    },
    /// Benchmark FrameGate idle suppression and LineParser throughput.
    Bench,
    /// List active macOS displays and bounds.
    Displays,
    /// Start local WebSocket brain server for native menu-bar clients.
    Serve {
        #[arg(long, default_value = "127.0.0.1:8765")]
        addr: String,
    },
    /// Run JSON-RPC 2.0 MCP server over stdio.
    Mcp,
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    match cli.command {
        Commands::Doctor { provider } => cmd_doctor(&provider).await,
        Commands::Run {
            text,
            voice_file,
            stt,
            provider,
            live,
            capture,
            log,
        } => cmd_run(text, voice_file, &stt, &provider, live, capture, &log).await,
        Commands::Replay { path } => cmd_replay(&path),
        Commands::Bench => cmd_bench(),
        Commands::Displays => cmd_displays(),
        Commands::Serve { addr } => cmd_serve(&addr).await,
        Commands::Mcp => cmd_mcp().await,
    }
}

fn perm_label(ok: bool) -> &'static str {
    if ok { "ok" } else { "MISSING" }
}

async fn cmd_doctor(provider: &str) -> Result<()> {
    let cfg = Config::default();
    let perms = check_permissions();
    println!("Glide Doctor (v{})", env!("CARGO_PKG_VERSION"));
    println!("  OS: {} ({})", std::env::consts::OS, std::env::consts::ARCH);
    println!("  Permissions:");
    println!("    Screen Recording : {}", perm_label(perms.screen_recording));
    println!("    Input Monitoring : {}", perm_label(perms.input_monitoring));
    println!("    Post Events      : {}", perm_label(perms.post_events));
    println!("    Accessibility    : {}", perm_label(perms.accessibility));
    println!(
        "  Provider '{provider}': {}",
        if cfg.has_credentials(provider) { "ok (ready)" } else { "MISSING key" }
    );
    for env_name in ["OPENAI_API_KEY", "ANTHROPIC_API_KEY", "GEMINI_API_KEY", "OPENROUTER_API_KEY"] {
        let state = if std::env::var(env_name).map(|v| !v.is_empty()).unwrap_or(false) {
            "set"
        } else {
            "unset"
        };
        println!("  Env {env_name}: {state}");
    }
    Ok(())
}

fn prompt_confirm(raw: &str, reason: &str) -> bool {
    eprint!("Confirm live action '{raw}' ({reason})? [y/N]: ");
    let _ = io::stderr().flush();
    let mut input = String::new();
    if io::stdin().read_line(&mut input).is_ok() {
        return matches!(input.trim().to_ascii_lowercase().as_str(), "y" | "yes");
    }
    false
}

async fn cmd_run(
    text: Option<String>,
    voice_file: Option<PathBuf>,
    stt_spec: &str,
    provider_spec: &str,
    live: bool,
    capture: bool,
    log_path: &Path,
) -> Result<()> {
    let goal = match (text, voice_file) {
        (Some(t), _) => t,
        (None, Some(wav)) => {
            let stt = build_stt(stt_spec)?;
            let transcript = stt.transcribe(&wav).await?;
            if transcript.is_empty() {
                println!("No speech detected in {} (silence gated).", wav.display());
                return Ok(());
            }
            println!("Transcript ({}): {transcript}", stt.name());
            transcript
        }
        (None, None) => anyhow::bail!("provide --text \"...\" or --voice-file <path.wav>"),
    };
    let goal = goal.as_str();
    let cfg = Config {
        provider: provider_spec.to_string(),
        ..Config::default()
    };
    let provider = build_provider(provider_spec, &cfg)?;
    let gate = SafetyGate {
        live,
        ..SafetyGate::default()
    };
    let decider = LocalDecider;
    let clock = SessionClock::default();
    let kill_switch = KillSwitch::new();

    let mut executor: Box<dyn Executor> = if live {
        Box::new(MacOsExecutor::new(kill_switch.clone())?)
    } else {
        Box::new(RecordingExecutor::default())
    };

    let t_obs_start = clock.now_ms();
    let frame = if capture {
        let bytes = capture_screen_png()?;
        Some(Frame::from_bytes(1, t_obs_start as u64, 0, 0, bytes))
    } else {
        None
    };
    let obs_ms = if capture { (clock.now_ms() - t_obs_start).max(0.1) } else { 0.4 };

    let t_infer_start = clock.now_ms();
    let plan_text = provider.plan(goal, frame.as_ref()).await?;
    let infer_ms = (clock.now_ms() - t_infer_start).max(0.1);

    let mut parser = LineParser::default();
    let mut outcomes = parser.push_chunk(&plan_text);
    if let Some(tail) = parser.flush() {
        outcomes.push(tail);
    }

    let mut tasks = TaskStore::default();
    let mut seq = 0usize;
    let mut records = Vec::new();

    println!(
        "Mode: {} | Provider: {} | Capture: {}",
        if live { "LIVE" } else { "DRY-RUN" },
        provider.name(),
        if frame.is_some() { "live-frame" } else { "none" }
    );

    for outcome in outcomes {
        match outcome {
            LineOutcome::Parsed(parsed) => {
                seq += 1;
                let verdict = gate.evaluate(&parsed.command);
                let risk_ans = decider.ask(DecisionKind::Risk, &parsed.raw).await;

                let approved = match verdict.action {
                    GateAction::Allow => true,
                    GateAction::Confirm => !live || prompt_confirm(&parsed.raw, &verdict.reason),
                    GateAction::Deny => false,
                };

                let verdict_str = match verdict.action {
                    GateAction::Allow => "allow",
                    GateAction::Confirm => {
                        if !live {
                            "would-ask"
                        } else if approved {
                            "confirmed"
                        } else {
                            "skipped"
                        }
                    }
                    GateAction::Deny => "deny",
                };

                match &parsed.command {
                    glide_core::commands::Command::TaskAdd { title } => {
                        tasks.add(title.clone());
                    }
                    glide_core::commands::Command::TaskActivate { id } => {
                        tasks.activate(id);
                    }
                    glide_core::commands::Command::TaskDone { id } => {
                        tasks.complete(id);
                    }
                    _ => {}
                }

                let t_exec_start = clock.now_ms();
                if approved {
                    executor.execute(&parsed.command)?;
                }
                let exec_ms = (clock.now_ms() - t_exec_start).max(0.05);

                println!(
                    "  [{seq}] {:<8} | {:<9} | {} (risk={:.2})",
                    parsed.command.verb_name(),
                    verdict_str,
                    parsed.raw,
                    verdict.risk.or(risk_ans.score).unwrap_or(0.0)
                );

                let rec = ActionClocks {
                    seq,
                    verb: parsed.command.verb_name().to_string(),
                    raw: parsed.raw,
                    verdict: verdict_str.to_string(),
                    obs_ms: if seq == 1 { obs_ms } else { 0.0 },
                    transport_ms: 0.2,
                    infer_ms: if seq == 1 { infer_ms } else { 0.0 },
                    dispatch_ms: 0.1,
                    app_ms: if live && approved { exec_ms } else { 0.0 },
                    feedback_ms: 0.3,
                };
                append_jsonl(log_path, &rec)?;
                records.push(rec);
            }
            LineOutcome::Rejected(rej) => {
                eprintln!("  [!] rejected: {} ({})", rej.raw, rej.reason);
            }
            LineOutcome::Prose => {}
        }
    }

    println!("\nTasks tracked: {}", tasks.list().len());
    println!("Telemetry saved to {}", log_path.display());
    println!("\n{}", format_replay_table(&records));
    Ok(())
}

fn cmd_replay(path: &Path) -> Result<()> {
    let raw = fs::read_to_string(path).with_context(|| format!("failed to read {}", path.display()))?;
    let mut records = Vec::new();
    for line in raw.lines().filter(|l| !l.trim().is_empty()) {
        records.push(serde_json::from_str::<ActionClocks>(line)?);
    }
    println!("{}", format_replay_table(&records));
    Ok(())
}

fn cmd_bench() -> Result<()> {
    let mut gate = FrameGate::new(0.02);
    let mut ring = FrameRing::new(8);
    let mut emitted = 0usize;
    let clock = SessionClock::default();

    for i in 0..1_000u64 {
        let bytes = if i % 50 == 0 {
            vec![(i % 255) as u8; 4096]
        } else {
            vec![10; 4096]
        };
        let frame = Frame::from_bytes(i, i * 16, 64, 64, bytes);
        if gate.should_emit(&frame) {
            emitted += 1;
            ring.push(frame);
        }
    }
    let elapsed_ms = clock.now_ms();
    println!(
        "Bench: processed 1000 frames in {elapsed_ms:.2} ms | emitted={emitted} (suppressed {}% idle frames) | ring_len={}",
        (1000 - emitted) * 100 / 1000,
        ring.len()
    );
    Ok(())
}

fn cmd_displays() -> Result<()> {
    let displays = active_displays();
    if displays.is_empty() {
        println!("No active displays detected.");
        return Ok(());
    }
    for d in displays {
        println!(
            "Display {} ({}x{} at {}, {}){}",
            d.id,
            d.width,
            d.height,
            d.x,
            d.y,
            if d.is_main { " [main]" } else { "" }
        );
    }
    Ok(())
}

async fn cmd_serve(addr: &str) -> Result<()> {
    let listener = TcpListener::bind(addr).await?;
    println!("Glide Brain WebSocket listening on ws://{addr}");
    loop {
        let (stream, _) = listener.accept().await?;
        tokio::spawn(async move {
            if let Ok(mut ws) = accept_async(stream).await {
                let gate = SafetyGate::default();
                let kill_switch = KillSwitch::new();
                while let Some(Ok(WsMessage::Text(txt))) = ws.next().await {
                    let reply = if let Ok(msg) = serde_json::from_str::<Value>(&txt) {
                        match msg["type"].as_str().unwrap_or("") {
                            "session.create" => json!({
                                "type": "session.created",
                                "mode": "dry-run",
                                "permissions": check_permissions()
                            }),
                            "kill_switch.trip" => {
                                kill_switch.record_escape();
                                kill_switch.record_escape();
                                json!({ "type": "kill_switch.tripped", "tripped": kill_switch.is_tripped() })
                            }
                            "command.run" => {
                                let line = msg["line"].as_str().unwrap_or("");
                                match glide_core::commands::parse_line(line, 0) {
                                    LineOutcome::Parsed(p) => {
                                        let v = gate.evaluate(&p.command);
                                        json!({ "type": "command.verdict", "verb": p.command.verb_name(), "verdict": v })
                                    }
                                    LineOutcome::Rejected(r) => json!({ "type": "command.rejected", "reason": r.reason }),
                                    LineOutcome::Prose => json!({ "type": "command.prose" }),
                                }
                            }
                            _ => json!({ "type": "pong" }),
                        }
                    } else {
                        match glide_core::commands::parse_line(&txt, 0) {
                            LineOutcome::Parsed(p) => {
                                let v = gate.evaluate(&p.command);
                                json!({ "status": "ok", "verb": p.command.verb_name(), "verdict": v })
                            }
                            LineOutcome::Rejected(r) => json!({ "status": "rejected", "reason": r.reason }),
                            LineOutcome::Prose => json!({ "status": "prose" }),
                        }
                    };
                    let _ = ws.send(WsMessage::Text(reply.to_string().into())).await;
                }
            }
        });
    }
}

async fn cmd_mcp() -> Result<()> {
    let stdin = io::stdin();
    let mut stdout = io::stdout();
    let gate = SafetyGate::default();

    for line in stdin.lock().lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let req: Value = match serde_json::from_str(&line) {
            Ok(v) => v,
            Err(_) => continue,
        };
        let id = req.get("id").cloned().unwrap_or(Value::Null);
        let method = req["method"].as_str().unwrap_or("");
        let result = match method {
            "initialize" => json!({
                "protocolVersion": "2024-11-05",
                "capabilities": { "tools": {} },
                "serverInfo": { "name": "glide-mcp", "version": env!("CARGO_PKG_VERSION") }
            }),
            "tools/list" => json!({
                "tools": [
                    {
                        "name": "glide_evaluate_command",
                        "description": "Parse and safety-evaluate a Glide desktop command line (dry-run safe).",
                        "inputSchema": {
                            "type": "object",
                            "properties": { "line": { "type": "string" } },
                            "required": ["line"]
                        }
                    },
                    {
                        "name": "glide_doctor",
                        "description": "Report macOS permissions and configured provider status.",
                        "inputSchema": { "type": "object", "properties": {} }
                    }
                ]
            }),
            "tools/call" => {
                let tool_name = req["params"]["name"].as_str().unwrap_or("");
                let payload = match tool_name {
                    "glide_doctor" => json!({
                        "os": std::env::consts::OS,
                        "arch": std::env::consts::ARCH,
                        "permissions": check_permissions()
                    }),
                    _ => {
                        let cmd_line = req["params"]["arguments"]["line"].as_str().unwrap_or("");
                        match glide_core::commands::parse_line(cmd_line, 0) {
                            LineOutcome::Parsed(p) => {
                                let v = gate.evaluate(&p.command);
                                json!({ "parsed": p, "verdict": v })
                            }
                            LineOutcome::Rejected(r) => json!({ "rejected": r }),
                            LineOutcome::Prose => json!({ "prose": true }),
                        }
                    }
                };
                json!({ "content": [{ "type": "text", "text": payload.to_string() }] })
            }
            _ => json!({}),
        };
        let resp = json!({ "jsonrpc": "2.0", "id": id, "result": result });
        writeln!(stdout, "{resp}")?;
        stdout.flush()?;
    }
    Ok(())
}
