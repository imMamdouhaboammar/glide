# Security Policy

## Safety Boundaries

Glide executes desktop actions only when explicitly launched with `--live` and after passing `SafetyGate`:

- **Dry-run by default**: Without `--live`, `glide run` uses `RecordingExecutor` and injects zero OS events.
- **Hard-deny rules**: Destructive shell payloads (`rm -rf`, `sudo`, `mkfs`, `dd if=`, fork bombs, `curl|sh`) are blocked unconditionally.
- **Explicit confirmation**: Irreversible key combos (`cmd+q`, `cmd+delete`, `cmd+v`) and persistent `drag`/`hold` inputs require interactive confirmation in `--live` mode.
- **Emergency stop**: Pressing `Esc` twice within 1 second trips `KillSwitch` and halts execution.

## Reporting a Vulnerability

Please report security issues privately via GitHub Security Advisories on this repository instead of opening a public issue.
