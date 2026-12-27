//! macOS implementation: CoreGraphics for permissions and pointer state, the
//! system `screencapture` and `afplay` tools for the screenshot and the sound.

use std::ffi::c_void;
use std::path::Path;
use std::process::{Command, Stdio};

use crate::screenshot::{screencapture_args, Rect};

pub const SCREENSHOTS_SUPPORTED: bool = true;

const SCREENCAPTURE: &str = "/usr/sbin/screencapture";
const AFPLAY: &str = "/usr/bin/afplay";
const CAPTURE_SOUND: &str = "/System/Library/Sounds/Glass.aiff";

/// `kCGEventSourceStateCombinedSessionState`
const COMBINED_SESSION_STATE: i32 = 0;
/// `kCGMouseButtonLeft`, `kCGMouseButtonRight`, `kCGMouseButtonCenter`
const MOUSE_BUTTONS: [u32; 3] = [0, 1, 2];

#[repr(C)]
#[derive(Clone, Copy)]
struct CGPoint {
    x: f64,
    y: f64,
}

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGPreflightScreenCaptureAccess() -> bool;
    fn CGRequestScreenCaptureAccess() -> bool;
    fn CGEventSourceButtonState(state_id: i32, button: u32) -> bool;
    fn CGEventCreate(source: *const c_void) -> *mut c_void;
    fn CGEventGetLocation(event: *const c_void) -> CGPoint;
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFRelease(cf: *const c_void);
}

pub fn screen_recording_granted() -> bool {
    // SAFETY: no arguments, no preconditions; available since macOS 10.15.
    unsafe { CGPreflightScreenCaptureAccess() }
}

pub fn request_screen_recording() -> bool {
    // SAFETY: as above. Registers the app in System Settings → Privacy &
    // Security → Screen Recording (so it appears in that list) and shows the
    // system prompt, at most once per install. Returns whether this process
    // may capture now, which stays false until the app is restarted after
    // the grant.
    unsafe { CGRequestScreenCaptureAccess() }
}

pub fn mouse_button_down() -> bool {
    MOUSE_BUTTONS.iter().any(|&button| {
        // SAFETY: plain value arguments; reads the session's button state and
        // needs no permission.
        unsafe { CGEventSourceButtonState(COMBINED_SESSION_STATE, button) }
    })
}

pub fn cursor_location() -> Option<(f64, f64)> {
    // SAFETY: `CGEventCreate(NULL)` returns a new event (or NULL) that we own
    // and release; its location is the current pointer position in global
    // display points with a top-left origin. Needs no permission.
    unsafe {
        let event = CGEventCreate(std::ptr::null());
        if event.is_null() {
            return None;
        }
        let point = CGEventGetLocation(event);
        CFRelease(event);
        (point.x.is_finite() && point.y.is_finite()).then_some((point.x, point.y))
    }
}

pub fn take_screenshot(rect: Option<Rect>, dest: &Path) -> Result<(), String> {
    let output = Command::new(SCREENCAPTURE)
        .args(screencapture_args(rect, dest))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .map_err(|err| format!("could not run {SCREENCAPTURE}: {err}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!(
            "screencapture failed ({}): {}",
            output.status,
            stderr.trim()
        ));
    }
    match std::fs::metadata(dest) {
        Ok(meta) if meta.len() > 0 => Ok(()),
        Ok(_) => Err("screencapture wrote an empty file".into()),
        Err(_) => Err("screencapture wrote no file".into()),
    }
}

pub fn play_capture_sound() {
    let spawned = Command::new(AFPLAY)
        .arg(CAPTURE_SOUND)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    if let Ok(mut child) = spawned {
        // Reap the child off-thread so it never lingers as a zombie.
        std::thread::spawn(move || {
            let _ = child.wait();
        });
    }
}
