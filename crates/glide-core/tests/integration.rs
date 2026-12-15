use glide_core::capture::{Frame, FrameGate, FrameRing};
use glide_core::commands::{LineOutcome, LineParser};
use glide_core::config::Config;
use glide_core::executor::{Executor, RecordingExecutor};
use glide_core::providers::DemoProvider;
use glide_core::providers::PlannerProvider;
use glide_core::safety::{GateAction, SafetyGate};
use glide_core::tasks::{TaskStatus, TaskStore};
use glide_core::telemetry::{ActionClocks, append_jsonl, format_replay_table};

#[tokio::test]
async fn end_to_end_demo_pipeline_with_safety_and_telemetry() {
    let provider = DemoProvider::new("demo:scripted");
    let plan = provider.plan("open notes", None).await.unwrap();

    let mut parser = LineParser::default();
    let mut outcomes = parser.push_chunk(&plan);
    if let Some(tail) = parser.flush() {
        outcomes.push(tail);
    }

    let gate = SafetyGate::default();
    let mut exec = RecordingExecutor::default();
    let mut tasks = TaskStore::default();
    let mut clocks = Vec::new();

    let log_path = std::env::temp_dir().join("glide_e2e_test.jsonl");
    let _ = std::fs::remove_file(&log_path);

    for (idx, outcome) in outcomes.into_iter().enumerate() {
        if let LineOutcome::Parsed(p) = outcome {
            let v = gate.evaluate(&p.command);
            assert_ne!(v.action, GateAction::Deny);

            match &p.command {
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

            let report = exec.execute(&p.command).unwrap();
            assert!(!report.injected);

            let rec = ActionClocks {
                seq: idx + 1,
                verb: p.command.verb_name().to_string(),
                raw: p.raw,
                verdict: "allow".into(),
                obs_ms: 0.4,
                transport_ms: 0.2,
                infer_ms: 1.0,
                dispatch_ms: 0.1,
                app_ms: 0.0,
                feedback_ms: 0.3,
            };
            append_jsonl(&log_path, &rec).unwrap();
            clocks.push(rec);
        }
    }

    assert!(!exec.log.is_empty());
    assert_eq!(tasks.list().len(), 1);
    assert_eq!(tasks.list()[0].status, TaskStatus::Done);

    let table = format_replay_table(&clocks);
    assert!(table.contains("task add"));
    let _ = std::fs::remove_file(&log_path);
}

#[test]
fn frame_gate_and_ring_suppress_static_frames() {
    let mut gate = FrameGate::new(0.05);
    let mut ring = FrameRing::new(2);

    let f1 = Frame::from_bytes(1, 10, 10, 10, vec![1; 100]);
    let f2 = Frame::from_bytes(2, 20, 10, 10, vec![1; 100]);
    let f3 = Frame::from_bytes(3, 30, 10, 10, vec![9; 100]);

    assert!(gate.should_emit(&f1));
    ring.push(f1);
    assert!(!gate.should_emit(&f2));
    assert!(gate.should_emit(&f3));
    ring.push(f3);

    assert_eq!(ring.len(), 2);
    assert_eq!(ring.latest().unwrap().seq, 3);
}

#[test]
fn parses_toml_config() {
    let raw = r#"
        provider = "ollama:qwen2.5-vl"
        decider = "local:heuristic"
        max_turns = 8
        fps = 1.5
        display = 0
        runs_dir = "runs"
        exclude_bundle_ids = ["com.1password.1password"]
        [key_envs]
    "#;
    let cfg = Config::from_toml(raw).unwrap();
    assert_eq!(cfg.provider, "ollama:qwen2.5-vl");
    assert_eq!(cfg.exclude_bundle_ids, vec!["com.1password.1password"]);
}
