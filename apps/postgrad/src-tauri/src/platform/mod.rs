//! Everything that talks to the operating system directly. macOS has the real
//! implementation; every other target gets a stub with the same functions so
//! the app builds and runs (without screenshots) for development on Linux.

use std::path::Path;

use crate::screenshot::Rect;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
use macos as imp;

#[cfg(not(target_os = "macos"))]
mod other;
#[cfg(not(target_os = "macos"))]
use other as imp;

/// The two macOS privacy permissions postgrad uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PermissionKind {
    ScreenRecording,
    Accessibility,
}

impl PermissionKind {
    /// Deep link to the matching pane of System Settings → Privacy & Security.
    pub fn settings_url(self) -> &'static str {
        match self {
            Self::ScreenRecording => {
                "x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture"
            }
            Self::Accessibility => {
                "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility"
            }
        }
    }
}

/// Whether this platform can take screenshots at all.
pub const SCREENSHOTS_SUPPORTED: bool = imp::SCREENSHOTS_SUPPORTED;

/// Whether the Screen Recording permission is granted. Never prompts.
pub fn screen_recording_granted() -> bool {
    imp::screen_recording_granted()
}

/// Asks for the Screen Recording permission (macOS shows its prompt the first
/// time only) and returns whether it is granted now.
pub fn request_screen_recording() -> bool {
    imp::request_screen_recording()
}

/// Whether the Accessibility permission is granted. Never prompts.
pub fn accessibility_granted() -> bool {
    postgrad_a11y::check_accessibility_permission()
}

/// Asks for the Accessibility permission (system prompt) and returns whether
/// it is granted now.
pub fn request_accessibility() -> bool {
    postgrad_a11y::request_accessibility_permission()
}

/// Whether any mouse button is held down right now. Needs no permission.
pub fn mouse_button_down() -> bool {
    imp::mouse_button_down()
}

/// The cursor position in global screen points (origin at the top-left of the
/// main display), read without going through the UI thread. `None` when this
/// platform has no such shortcut; callers then ask Tauri.
pub fn cursor_location() -> Option<(f64, f64)> {
    imp::cursor_location()
}

/// Writes a JPEG screenshot of `rect` (global screen points; `None` = the
/// main display) to `dest`.
pub fn take_screenshot(rect: Option<Rect>, dest: &Path) -> Result<(), String> {
    imp::take_screenshot(rect, dest)
}

/// Plays the short "saved" sound without blocking.
pub fn play_capture_sound() {
    imp::play_capture_sound()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn permission_kind_parses_the_frontend_names() {
        let kind: PermissionKind = serde_json::from_str("\"screenRecording\"").unwrap();
        assert_eq!(kind, PermissionKind::ScreenRecording);
        let kind: PermissionKind = serde_json::from_str("\"accessibility\"").unwrap();
        assert_eq!(kind, PermissionKind::Accessibility);
        assert!(serde_json::from_str::<PermissionKind>("\"camera\"").is_err());
    }

    #[test]
    fn settings_urls_point_at_the_right_panes() {
        assert!(PermissionKind::ScreenRecording
            .settings_url()
            .ends_with("?Privacy_ScreenCapture"));
        assert!(PermissionKind::Accessibility
            .settings_url()
            .ends_with("?Privacy_Accessibility"));
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn nothing_is_granted_or_captured_off_macos() {
        assert!(!screen_recording_granted());
        assert!(!request_screen_recording());
        assert!(!accessibility_granted());
        assert!(!mouse_button_down());
        assert!(cursor_location().is_none());
        assert!(take_screenshot(None, Path::new("/nonexistent/x.jpg")).is_err());
    }
}
