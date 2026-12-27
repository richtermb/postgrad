//! Stub for non-macOS targets (Linux development builds): no permissions, no
//! screenshots, no sound.

use std::path::Path;

use crate::screenshot::Rect;

pub const SCREENSHOTS_SUPPORTED: bool = false;

pub fn screen_recording_granted() -> bool {
    false
}

pub fn request_screen_recording() -> bool {
    false
}

pub fn mouse_button_down() -> bool {
    false
}

pub fn cursor_location() -> Option<(f64, f64)> {
    None
}

pub fn take_screenshot(_rect: Option<Rect>, _dest: &Path) -> Result<(), String> {
    Err("screenshots are only supported on macOS".into())
}

pub fn play_capture_sound() {}
