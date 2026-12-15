//! macOS Accessibility (AXUIElement) inspection, display enumeration, and window discovery.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DisplayInfo {
    pub id: u32,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub is_main: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WindowInfo {
    pub window_id: u32,
    pub owner_pid: i32,
    pub owner_name: String,
    pub title: String,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AxElementSummary {
    pub role: String,
    pub title: String,
    pub is_secure: bool,
}

#[cfg(target_os = "macos")]
mod macos_ax {
    use super::DisplayInfo;
    use std::ffi::c_void;

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    pub struct CGRect {
        pub x: f64,
        pub y: f64,
        pub width: f64,
        pub height: f64,
    }

    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        pub fn CGMainDisplayID() -> u32;
        pub fn CGGetActiveDisplayList(
            max_displays: u32,
            active_displays: *mut u32,
            display_count: *mut u32,
        ) -> i32;
        pub fn CGDisplayBounds(display: u32) -> CGRect;
    }

    pub fn list_active_displays() -> Vec<DisplayInfo> {
        let mut count: u32 = 0;
        // SAFETY: Querying display count with null buffer is safe per CoreGraphics API.
        let err = unsafe { CGGetActiveDisplayList(0, std::ptr::null_mut(), &mut count) };
        if err != 0 || count == 0 {
            return Vec::new();
        }
        let mut ids = vec![0u32; count as usize];
        // SAFETY: `ids` has capacity `count` and `count` is updated by CoreGraphics.
        let err = unsafe { CGGetActiveDisplayList(count, ids.as_mut_ptr(), &mut count) };
        if err != 0 {
            return Vec::new();
        }
        // SAFETY: `CGMainDisplayID` takes no arguments and returns the main display ID.
        let main_id = unsafe { CGMainDisplayID() };
        ids.truncate(count as usize);
        ids.into_iter()
            .map(|id| {
                // SAFETY: `id` was returned by `CGGetActiveDisplayList`.
                let bounds = unsafe { CGDisplayBounds(id) };
                DisplayInfo {
                    id,
                    x: bounds.x,
                    y: bounds.y,
                    width: bounds.width,
                    height: bounds.height,
                    is_main: id == main_id,
                }
            })
            .collect()
    }

    #[allow(dead_code)]
    pub type CFTypeRef = *const c_void;
}

/// Lists active physical/virtual displays on macOS (empty on other OSes).
pub fn active_displays() -> Vec<DisplayInfo> {
    #[cfg(target_os = "macos")]
    {
        macos_ax::list_active_displays()
    }
    #[cfg(not(target_os = "macos"))]
    {
        Vec::new()
    }
}

/// Redacts secure text fields so password values are never exposed to vision or logs.
pub fn redact_ax_value(role: &str, value: Option<&str>) -> Option<String> {
    if role == "AXSecureTextField" {
        return Some("[REDACTED]".to_string());
    }
    value.map(|v| v.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_secure_text_fields() {
        assert_eq!(
            redact_ax_value("AXSecureTextField", Some("hunter2")),
            Some("[REDACTED]".to_string())
        );
        assert_eq!(
            redact_ax_value("AXTextField", Some("hello")),
            Some("hello".to_string())
        );
    }
}
