<h1 align="center">Glide</h1>

<p align="center">
  <b>Single-binary, model-agnostic Rust voice-and-screen computer-use agent.</b>
</p>

<p align="center">
  <a href="https://github.com/imMamdouhaboammar/glide/actions/workflows/ci.yml"><img src="https://github.com/imMamdouhaboammar/glide/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue" alt="License: MIT"></a>
  <img src="https://img.shields.io/badge/Rust-2024-orange?logo=rust" alt="Rust 2024">
  <img src="https://img.shields.io/badge/macOS-14%2B-black?logo=apple" alt="macOS 14 or later">
</p>

Glide is an open-source, zero-subscription Rust desktop agent that works with any model — OpenAI, Anthropic, Google Gemini, OpenRouter, or local models via Ollama, LM Studio, and vLLM. It gates unchanged screen frames to prevent idle token burn, streams commands line-by-line through a fail-closed safety gate, and logs Six-Clock latency telemetry to local JSONL.

## Try it in 60 seconds

```bash
git clone https://github.com/imMamdouhaboammar/glide && cd glide
cargo install --path crates/glide-cli
glide doctor
glide run --text "search for Jev in Contacts"
```

No API key yet? `glide run` defaults to `demo:scripted` and **Dry-run** mode — it plans steps, evaluates every command through `SafetyGate`, and injects zero OS events.

## How it works

```mermaid
flowchart LR
    S["Screen Capture + FrameGate (Zero Idle Burn)"] -->|"changed frames"| P["PlannerProvider (Streaming LineParser)"]
    V["Voice WAV + RMS VAD + STT"] -->|"transcript"| D["LocalDecider (for_me / risk / done)"]
    D --> P
    P -->|"one command per line"| G["SafetyGate (Dry-run / Confirm / Hard-Deny)"]
    G -->|"--live + approved"| E["MacOsExecutor (CoreGraphics CGEvent)"]
    E -->|"Six-Clock JSONL"| T["Telemetry & Replay"]
    K["Esc x2 KillSwitch"] -.->|"halt <= 1s"| E
```

## Features

- **Single native Rust binary.** Zero Python virtualenvs, zero Electron bloat, zero hourly caps.
- **Any model (`vendor:model`).** Supports `openai:*`, `anthropic:*`, `gemini:*`, `openrouter:*`, `ollama:*`, `lmstudio:*`, `vllm:*`, and offline `demo:scripted`.
- **Zero idle token burn.** `FrameGate` computes SHA-256 + byte-delta ratios and suppresses static frames (`glide bench` suppresses 96% of idle frames in <300ms).
- **Voice-ready with RMS VAD.** Reads 16-bit PCM WAV files, gates silence via RMS energy, and transcribes via `demo:stt` or `openai:whisper-1`.
- **Fail-closed `SafetyGate`.** Dry-run by default (`--live` required for OS injection), hard-denies destructive shell patterns (`rm -rf`, `sudo`, `curl|sh`), requires confirmation for irreversible combos (`cmd+q`, `cmd+delete`, `cmd+v`), and halts on `Esc` pressed twice within 1 second.
- **Native macOS FFI.** Direct `CoreGraphics` / `ApplicationServices` bindings for `CGPreflight*` TCC permission checks, `CGEvent` mouse/keyboard injection, and `screencapture` frame capture.
- **Six-Clock telemetry.** Logs `obs_ms`, `transport_ms`, `infer_ms`, `dispatch_ms`, `app_ms`, and `feedback_ms` to local JSONL (`glide replay <path>`).
- **MCP & WebSocket brain.** `glide mcp` exposes `glide_evaluate_command` and `glide_doctor` over JSON-RPC 2.0 stdio; `glide serve` runs a local WebSocket brain server.

## Command Line

```bash
glide doctor                                  # Check macOS permissions & env keys (names only)
glide run --text "open notes"                 # Dry-run with demo:scripted
glide run --voice-file clip.wav               # Voice-driven dry-run with RMS VAD + STT
glide run --live --capture --text "..." --provider openai:gpt-4o-mini
glide replay runs/latest.jsonl                # Print Six-Clock latency table
glide bench                                   # Benchmark FrameGate idle suppression
glide serve --addr 127.0.0.1:8765             # Start WebSocket brain server
glide mcp                                     # Start JSON-RPC 2.0 MCP server over stdio
```

## Architecture

| Crate | Purpose |
|:---|:---|
| `crates/glide-core` | Streaming `LineParser`, `SafetyGate`, `FrameGate`/`FrameRing`, `AudioBuffer` VAD/STT, `PlannerProvider`, `LocalDecider`, `MacOsExecutor`, Six-Clock telemetry |
| `crates/glide-cli` | `glide` binary (`doctor`, `run`, `replay`, `bench`, `serve`, `mcp`) |

## License

MIT — see [LICENSE](LICENSE).
