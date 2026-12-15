//! OS input executor, kill-switch, and native macOS permission/event bindings.

use crate::commands::{Command, MouseButton};
use anyhow::{Result, anyhow};
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PermissionStatus {
    pub screen_recording: bool,
    pub input_monitoring: bool,
    pub post_events: bool,
    pub accessibility: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExecReport {
    pub verb: String,
    pub injected: bool,
    pub detail: String,
}

/// Emergency stop triggered by pressing Escape twice within 1 second.
#[derive(Debug, Clone, Default)]
pub struct KillSwitch {
    tripped: Arc<AtomicBool>,
    last_escape: Arc<Mutex<Option<Instant>>>,
}

impl KillSwitch {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_tripped(&self) -> bool {
        self.tripped.load(Ordering::SeqCst)
    }

    pub fn reset(&self) {
        self.tripped.store(false, Ordering::SeqCst);
        if let Ok(mut guard) = self.last_escape.lock() {
            *guard = None;
        }
    }

    /// Records an Escape key press; trips the kill-switch if pressed twice within 1s.
    pub fn record_escape_at(&self, now: Instant) -> bool {
        if let Ok(mut guard) = self.last_escape.lock() {
            if let Some(prev) = *guard
                && now.duration_since(prev) <= Duration::from_secs(1)
            {
                self.tripped.store(true, Ordering::SeqCst);
                return true;
            }
            *guard = Some(now);
        }
        false
    }

    pub fn record_escape(&self) -> bool {
        self.record_escape_at(Instant::now())
    }
}

pub trait Executor: Send + Sync {
    fn execute(&mut self, cmd: &Command) -> Result<ExecReport>;
}

/// Dry-run and test double that records commands without posting OS events.
#[derive(Debug, Default)]
pub struct RecordingExecutor {
    pub log: Vec<Command>,
}

impl Executor for RecordingExecutor {
    fn execute(&mut self, cmd: &Command) -> Result<ExecReport> {
        self.log.push(cmd.clone());
        Ok(ExecReport {
            verb: cmd.verb_name().to_string(),
            injected: false,
            detail: "recorded (dry-run)".to_string(),
        })
    }
}

#[cfg(target_os = "macos")]
mod macos_ffi {
    use std::ffi::c_void;

    pub type CGEventRef = *mut c_void;
    pub type CGEventSourceRef = *mut c_void;

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct CGPoint {
        pub x: f64,
        pub y: f64,
    }

    pub const K_CG_HID_EVENT_TAP: u32 = 0;
    pub const K_CG_EVENT_SOURCE_STATE_PRIVATE: i32 = -1;

    pub const K_CG_EVENT_LEFT_MOUSE_DOWN: u32 = 1;
    pub const K_CG_EVENT_LEFT_MOUSE_UP: u32 = 2;
    pub const K_CG_EVENT_RIGHT_MOUSE_DOWN: u32 = 3;
    pub const K_CG_EVENT_RIGHT_MOUSE_UP: u32 = 4;
    pub const K_CG_EVENT_MOUSE_MOVED: u32 = 5;
    pub const K_CG_EVENT_LEFT_MOUSE_DRAGGED: u32 = 6;
    pub const K_CG_EVENT_OTHER_MOUSE_DOWN: u32 = 25;
    pub const K_CG_EVENT_OTHER_MOUSE_UP: u32 = 26;

    pub const K_CG_MOUSE_BUTTON_LEFT: u32 = 0;
    pub const K_CG_MOUSE_BUTTON_RIGHT: u32 = 1;
    pub const K_CG_MOUSE_BUTTON_CENTER: u32 = 2;

    pub const K_CG_EVENT_FLAG_MASK_SHIFT: u64 = 0x0002_0000;
    pub const K_CG_EVENT_FLAG_MASK_CONTROL: u64 = 0x0004_0000;
    pub const K_CG_EVENT_FLAG_MASK_ALTERNATE: u64 = 0x0008_0000;
    pub const K_CG_EVENT_FLAG_MASK_COMMAND: u64 = 0x0010_0000;

    pub const K_CG_SCROLL_EVENT_UNIT_PIXEL: u32 = 0;

    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        pub fn CGPreflightScreenCaptureAccess() -> bool;
        pub fn CGPreflightListenEventAccess() -> bool;
        pub fn CGPreflightPostEventAccess() -> bool;
        pub fn CGEventSourceCreate(state_id: i32) -> CGEventSourceRef;
        pub fn CGEventCreateMouseEvent(
            source: CGEventSourceRef,
            mouse_type: u32,
            mouse_cursor_position: CGPoint,
            mouse_button: u32,
        ) -> CGEventRef;
        pub fn CGEventCreateKeyboardEvent(
            source: CGEventSourceRef,
            virtual_key: u16,
            key_down: bool,
        ) -> CGEventRef;
        pub fn CGEventCreateScrollWheelEvent(
            source: CGEventSourceRef,
            units: u32,
            wheel_count: u32,
            wheel1: i32,
            wheel2: i32,
        ) -> CGEventRef;
        pub fn CGEventKeyboardSetUnicodeString(
            event: CGEventRef,
            string_length: libc::c_ulong,
            unicode_string: *const u16,
        );
        pub fn CGEventSetFlags(event: CGEventRef, flags: u64);
        pub fn CGEventSetIntegerValueField(event: CGEventRef, field: u32, value: i64);
        pub fn CGEventPost(tap: u32, event: CGEventRef);
        pub fn CFRelease(cf: *const c_void);
    }

    #[link(name = "ApplicationServices", kind = "framework")]
    unsafe extern "C" {
        pub fn AXIsProcessTrusted() -> bool;
    }

    pub fn keycode_for(name: &str) -> Option<u16> {
        let code = match name {
            "a" => 0x00, "s" => 0x01, "d" => 0x02, "f" => 0x03, "h" => 0x04,
            "g" => 0x05, "z" => 0x06, "x" => 0x07, "c" => 0x08, "v" => 0x09,
            "b" => 0x0B, "q" => 0x0C, "w" => 0x0D, "e" => 0x0E, "r" => 0x0F,
            "y" => 0x10, "t" => 0x11, "1" => 0x12, "2" => 0x13, "3" => 0x14,
            "4" => 0x15, "6" => 0x16, "5" => 0x17, "=" => 0x18, "9" => 0x19,
            "7" => 0x1A, "-" => 0x1B, "8" => 0x1C, "0" => 0x1D, "]" => 0x1E,
            "o" => 0x1F, "u" => 0x20, "[" => 0x21, "i" => 0x22, "p" => 0x23,
            "return" => 0x24, "l" => 0x25, "j" => 0x26, "'" => 0x27, "k" => 0x28,
            ";" => 0x29, "\\" => 0x2A, "," => 0x2B, "/" => 0x2C, "n" => 0x2D,
            "m" => 0x2E, "." => 0x2F, "tab" => 0x30, "space" => 0x31, "`" => 0x32,
            "delete" => 0x33, "escape" => 0x35,
            "left" => 0x7B, "right" => 0x7C, "down" => 0x7D, "up" => 0x7E,
            "home" => 0x73, "end" => 0x77, "pageup" => 0x74, "pagedown" => 0x79,
            _ => return None,
        };
        Some(code)
    }
}

/// Queries native macOS TCC permissions without prompting.
pub fn check_permissions() -> PermissionStatus {
    #[cfg(target_os = "macos")]
    // SAFETY: CoreGraphics and ApplicationServices preflight functions take no pointers
    // and safely return boolean TCC authorization status on the calling thread.
    unsafe {
        PermissionStatus {
            screen_recording: macos_ffi::CGPreflightScreenCaptureAccess(),
            input_monitoring: macos_ffi::CGPreflightListenEventAccess(),
            post_events: macos_ffi::CGPreflightPostEventAccess(),
            accessibility: macos_ffi::AXIsProcessTrusted(),
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        PermissionStatus {
            screen_recording: false,
            input_monitoring: false,
            post_events: false,
            accessibility: false,
        }
    }
}

/// Captures the main display to PNG bytes using macOS `screencapture`.
pub fn capture_screen_png() -> Result<Vec<u8>> {
    #[cfg(target_os = "macos")]
    {
        let tmp = std::env::temp_dir().join(format!("glide-cap-{}.png", uuid::Uuid::new_v4()));
        let status = std::process::Command::new("screencapture")
            .args(["-x", "-t", "png"])
            .arg(&tmp)
            .status()?;
        if !status.success() {
            return Err(anyhow!("screencapture failed with status {status}"));
        }
        let bytes = std::fs::read(&tmp)?;
        let _ = std::fs::remove_file(&tmp);
        Ok(bytes)
    }
    #[cfg(not(target_os = "macos"))]
    {
        Err(anyhow!("screen capture is only supported on macOS"))
    }
}

/// Native macOS CGEvent executor for `--live` mode.
pub struct MacOsExecutor {
    kill_switch: KillSwitch,
}

impl MacOsExecutor {
    pub fn new(kill_switch: KillSwitch) -> Result<Self> {
        let perms = check_permissions();
        if !perms.post_events && !perms.accessibility {
            return Err(anyhow!(
                "missing Accessibility / PostEvent permission; grant access in System Settings > Privacy & Security"
            ));
        }
        Ok(Self { kill_switch })
    }
}

#[cfg(target_os = "macos")]
struct EventSourceGuard(macos_ffi::CGEventSourceRef);

#[cfg(target_os = "macos")]
impl Drop for EventSourceGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: `self.0` was returned by `CGEventSourceCreate` and is non-null.
            unsafe { macos_ffi::CFRelease(self.0) };
        }
    }
}

#[cfg(target_os = "macos")]
impl Executor for MacOsExecutor {
    fn execute(&mut self, cmd: &Command) -> Result<ExecReport> {
        if self.kill_switch.is_tripped() {
            return Err(anyhow!("execution halted: Esc x2 kill-switch tripped"));
        }

        use macos_ffi::*;

        // SAFETY: All CGEvent calls below receive either a valid `CGEventSourceRef`
        // (or null, which CoreGraphics accepts as default source) and valid non-null
        // UTF-16 slices for `CGEventKeyboardSetUnicodeString`. Every non-null `CGEventRef`
        // is released immediately after `CGEventPost`, and `EventSourceGuard` releases `source`.
        unsafe {
            let source_guard = EventSourceGuard(CGEventSourceCreate(K_CG_EVENT_SOURCE_STATE_PRIVATE));
            let source = source_guard.0;
            let post = |ev: CGEventRef| {
                if !ev.is_null() {
                    CGEventPost(K_CG_HID_EVENT_TAP, ev);
                    CFRelease(ev);
                }
            };

            match cmd {
                Command::Move { x, y } => {
                    let ev = CGEventCreateMouseEvent(
                        source,
                        K_CG_EVENT_MOUSE_MOVED,
                        CGPoint { x: *x as f64, y: *y as f64 },
                        K_CG_MOUSE_BUTTON_LEFT,
                    );
                    post(ev);
                }
                Command::Click { x, y, button, count } => {
                    let (down, up, btn) = match button {
                        MouseButton::Left => (K_CG_EVENT_LEFT_MOUSE_DOWN, K_CG_EVENT_LEFT_MOUSE_UP, K_CG_MOUSE_BUTTON_LEFT),
                        MouseButton::Right => (K_CG_EVENT_RIGHT_MOUSE_DOWN, K_CG_EVENT_RIGHT_MOUSE_UP, K_CG_MOUSE_BUTTON_RIGHT),
                        MouseButton::Middle => (K_CG_EVENT_OTHER_MOUSE_DOWN, K_CG_EVENT_OTHER_MOUSE_UP, K_CG_MOUSE_BUTTON_CENTER),
                    };
                    let pt = CGPoint { x: *x as f64, y: *y as f64 };
                    for click_num in 1..=*count {
                        let ev_down = CGEventCreateMouseEvent(source, down, pt, btn);
                        if !ev_down.is_null() {
                            CGEventSetIntegerValueField(ev_down, 1, click_num as i64);
                            post(ev_down);
                        }
                        let ev_up = CGEventCreateMouseEvent(source, up, pt, btn);
                        if !ev_up.is_null() {
                            CGEventSetIntegerValueField(ev_up, 1, click_num as i64);
                            post(ev_up);
                        }
                    }
                }
                Command::Double { x, y } => {
                    let pt = CGPoint { x: *x as f64, y: *y as f64 };
                    for click_num in 1..=2 {
                        let ev_down = CGEventCreateMouseEvent(source, K_CG_EVENT_LEFT_MOUSE_DOWN, pt, K_CG_MOUSE_BUTTON_LEFT);
                        if !ev_down.is_null() {
                            CGEventSetIntegerValueField(ev_down, 1, click_num);
                            post(ev_down);
                        }
                        let ev_up = CGEventCreateMouseEvent(source, K_CG_EVENT_LEFT_MOUSE_UP, pt, K_CG_MOUSE_BUTTON_LEFT);
                        if !ev_up.is_null() {
                            CGEventSetIntegerValueField(ev_up, 1, click_num);
                            post(ev_up);
                        }
                    }
                }
                Command::Drag { x1, y1, x2, y2 } => {
                    let start = CGPoint { x: *x1 as f64, y: *y1 as f64 };
                    let end = CGPoint { x: *x2 as f64, y: *y2 as f64 };
                    post(CGEventCreateMouseEvent(source, K_CG_EVENT_LEFT_MOUSE_DOWN, start, K_CG_MOUSE_BUTTON_LEFT));
                    post(CGEventCreateMouseEvent(source, K_CG_EVENT_LEFT_MOUSE_DRAGGED, end, K_CG_MOUSE_BUTTON_LEFT));
                    post(CGEventCreateMouseEvent(source, K_CG_EVENT_LEFT_MOUSE_UP, end, K_CG_MOUSE_BUTTON_LEFT));
                }
                Command::Scroll { x, y, dx, dy } => {
                    post(CGEventCreateMouseEvent(
                        source,
                        K_CG_EVENT_MOUSE_MOVED,
                        CGPoint { x: *x as f64, y: *y as f64 },
                        K_CG_MOUSE_BUTTON_LEFT,
                    ));
                    let ev = CGEventCreateScrollWheelEvent(source, K_CG_SCROLL_EVENT_UNIT_PIXEL, 2, *dy, *dx);
                    post(ev);
                }
                Command::Type { text } => {
                    let utf16: Vec<u16> = text.encode_utf16().collect();
                    let ev_down = CGEventCreateKeyboardEvent(source, 0, true);
                    if !ev_down.is_null() {
                        CGEventKeyboardSetUnicodeString(ev_down, utf16.len() as libc::c_ulong, utf16.as_ptr());
                        post(ev_down);
                    }
                    let ev_up = CGEventCreateKeyboardEvent(source, 0, false);
                    if !ev_up.is_null() {
                        CGEventKeyboardSetUnicodeString(ev_up, utf16.len() as libc::c_ulong, utf16.as_ptr());
                        post(ev_up);
                    }
                }
                Command::Press { keys } => {
                    let mut flags = 0u64;
                    let mut primary: Option<u16> = None;
                    for k in keys {
                        match k.as_str() {
                            "cmd" => flags |= K_CG_EVENT_FLAG_MASK_COMMAND,
                            "shift" => flags |= K_CG_EVENT_FLAG_MASK_SHIFT,
                            "control" => flags |= K_CG_EVENT_FLAG_MASK_CONTROL,
                            "option" => flags |= K_CG_EVENT_FLAG_MASK_ALTERNATE,
                            other => primary = keycode_for(other),
                        }
                    }
                    if let Some(code) = primary {
                        let ev_down = CGEventCreateKeyboardEvent(source, code, true);
                        if !ev_down.is_null() {
                            CGEventSetFlags(ev_down, flags);
                            post(ev_down);
                        }
                        let ev_up = CGEventCreateKeyboardEvent(source, code, false);
                        if !ev_up.is_null() {
                            CGEventSetFlags(ev_up, flags);
                            post(ev_up);
                        }
                    }
                }
                Command::Wait { ms } => {
                    std::thread::sleep(Duration::from_millis(*ms));
                }
                _ => {}
            }
        }

        Ok(ExecReport {
            verb: cmd.verb_name().to_string(),
            injected: cmd.is_mutating(),
            detail: "posted via CGEvent".to_string(),
        })
    }
}

#[cfg(not(target_os = "macos"))]
impl Executor for MacOsExecutor {
    fn execute(&mut self, _cmd: &Command) -> Result<ExecReport> {
        Err(anyhow!("MacOsExecutor requires macOS"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kill_switch_trips_on_double_escape_within_1s() {
        let ks = KillSwitch::new();
        let t0 = Instant::now();
        assert!(!ks.record_escape_at(t0));
        assert!(!ks.is_tripped());
        assert!(ks.record_escape_at(t0 + Duration::from_millis(400)));
        assert!(ks.is_tripped());
    }

    #[test]
    fn kill_switch_ignores_slow_double_escape() {
        let ks = KillSwitch::new();
        let t0 = Instant::now();
        assert!(!ks.record_escape_at(t0));
        assert!(!ks.record_escape_at(t0 + Duration::from_millis(1500)));
        assert!(!ks.is_tripped());
    }
}
