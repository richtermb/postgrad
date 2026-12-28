//! One capture: hints from the focused window, a screenshot, and the hand-off
//! to the core. Shared by the mouse shake, the tray and the `capture_now`
//! command. Always runs on a worker thread, never on the UI thread.

use std::fmt;
use std::thread;
use std::time::Duration;

use postgrad_a11y::{create_tree_walker, TreeSnapshot, TreeWalkResult, TreeWalkerConfig};
use postgrad_core::{Capture, NewCapture};
use tauri::{AppHandle, Manager};
use tauri_plugin_notification::NotificationExt;

use crate::events::{emit_notice, NoticeKind};
use crate::screenshot::{
    choose_capture_rect, monitor_rect_points, physical_to_points, temp_screenshot_path, Rect,
};
use crate::state::AppState;
use crate::{platform, MAIN_WINDOW};

/// Below this many characters of window text the walk is repeated once:
/// Chromium and Electron apps build their accessibility tree lazily, so the
/// first read after focus often returns next to nothing.
const TINY_TEXT_CHARS: usize = 200;
const REWALK_DELAY: Duration = Duration::from_millis(700);
/// How long the previously active app gets to come forward after postgrad
/// hides itself for a manual capture.
const HIDE_SETTLE: Duration = Duration::from_millis(500);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trigger {
    /// The mouse-shake gesture.
    Shake,
    /// "Capture now" from the tray menu or the app window.
    Manual,
}

#[derive(Debug)]
pub enum CaptureError {
    /// Another capture is being taken.
    Busy,
    /// postgrad's own window is in front; there is nothing to save.
    OwnWindow,
    /// The focused app is never captured (password managers and the like).
    ExcludedApp,
    Core(postgrad_core::Error),
}

impl fmt::Display for CaptureError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Busy => write!(f, "a capture is already in progress"),
            Self::OwnWindow => write!(
                f,
                "postgrad itself is in front: switch to what you are reading first"
            ),
            Self::ExcludedApp => write!(
                f,
                "not saved: the app in front is one postgrad never captures"
            ),
            Self::Core(err) => write!(f, "{err}"),
        }
    }
}

/// What the focused window told us about itself. All empty when the
/// Accessibility permission is missing or nothing is focused.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Hints {
    pub app: String,
    pub title: String,
    pub url: Option<String>,
    pub document_path: Option<String>,
    pub text: Option<String>,
    /// The window's frame in global screen points.
    pub window: Option<Rect>,
}

impl Hints {
    fn text_chars(&self) -> usize {
        self.text
            .as_deref()
            .map_or(0, |text| text.trim().chars().count())
    }
}

fn non_blank(value: Option<String>) -> Option<String> {
    value.filter(|v| !v.trim().is_empty())
}

/// Hints from a walker snapshot. The walker was configured with a 1x1 point
/// "monitor" at the origin (see [`walker_config`]), so the window bounds it
/// reports as fractions of the monitor are plain global points.
pub fn hints_from_snapshot(snapshot: TreeSnapshot) -> Hints {
    Hints {
        app: snapshot.app_name.trim().to_string(),
        title: snapshot.window_name.trim().to_string(),
        url: non_blank(snapshot.browser_url),
        document_path: non_blank(snapshot.document_path),
        text: non_blank(Some(snapshot.text_content)),
        window: snapshot
            .window_bounds
            .map(|b| Rect::new(b.x, b.y, b.width, b.height)),
    }
}

/// The walker normalizes the focused window's frame to the configured monitor.
/// A unit monitor at the origin makes that normalization the identity, which
/// gives us the frame in global points for `screencapture -R`.
pub fn walker_config() -> TreeWalkerConfig {
    TreeWalkerConfig {
        monitor_x: 0.0,
        monitor_y: 0.0,
        monitor_width: 1.0,
        monitor_height: 1.0,
        ..TreeWalkerConfig::default()
    }
}

/// Whether the first walk returned so little text that a second look is worth
/// the wait.
pub fn needs_rewalk(hints: &Hints) -> bool {
    hints.text_chars() < TINY_TEXT_CHARS
}

/// Of two walks of the same window, the one with more text; the first wins a
/// tie. Fields the better walk lacks are filled in from the other.
pub fn better_hints(first: Hints, second: Hints) -> Hints {
    let (mut best, other) = if second.text_chars() > first.text_chars() {
        (second, first)
    } else {
        (first, second)
    };
    if best.app.is_empty() {
        best.app = other.app;
    }
    if best.title.is_empty() {
        best.title = other.title;
    }
    best.url = best.url.or(other.url);
    best.document_path = best.document_path.or(other.document_path);
    best.window = best.window.or(other.window);
    best
}

/// What to call a capture in the "Saved" notification.
pub fn display_title(capture: &Capture) -> &str {
    [capture.title.trim(), capture.app.trim()]
        .into_iter()
        .find(|s| !s.is_empty())
        .unwrap_or("Untitled capture")
}

/// Shown in the app (with a button, see `NoticeKind::action`) when a capture
/// was saved without its screenshot for lack of the permission.
pub const NO_SCREEN_RECORDING_NOTICE: &str =
    "Saved without a screenshot, because postgrad is not allowed to record the screen yet. \
     Allow it under Screen Recording in System Settings, then restart postgrad.";

/// The text of the system notification for a stored capture. `problem` is
/// why it has no screenshot, when it has none and that is worth saying.
pub fn saved_notification(capture: &Capture, problem: Option<NoticeKind>) -> String {
    let title = display_title(capture);
    match problem {
        Some(NoticeKind::NoScreenRecording) => format!(
            "Saved \u{201c}{title}\u{201d}, but without a screenshot: postgrad is not allowed to \
             record the screen yet. Open postgrad and follow the Screen Recording notice there: \
             switch postgrad on in the list that opens, then restart postgrad."
        ),
        Some(_) => format!(
            "Saved \u{201c}{title}\u{201d}, but the screenshot could not be taken. \
             Open postgrad to see why."
        ),
        None => format!("Saved: {title}"),
    }
}

enum Walk {
    Hints(Hints),
    Excluded,
}

fn walk_once() -> Walk {
    let walker = create_tree_walker(walker_config());
    match walker.walk_focused_window() {
        Ok(TreeWalkResult::Found(snapshot)) => Walk::Hints(hints_from_snapshot(snapshot)),
        Ok(TreeWalkResult::Skipped(_)) => Walk::Excluded,
        Ok(TreeWalkResult::NotFound) => Walk::Hints(Hints::default()),
        Err(err) => {
            eprintln!("postgrad: reading the focused window failed: {err}");
            Walk::Hints(Hints::default())
        }
    }
}

/// Reads the focused window, a second time if the first read came back thin.
fn gather_hints() -> Walk {
    if !platform::accessibility_granted() {
        return Walk::Hints(Hints::default());
    }
    let first = match walk_once() {
        Walk::Hints(hints) => hints,
        Walk::Excluded => return Walk::Excluded,
    };
    if !needs_rewalk(&first) {
        return Walk::Hints(first);
    }
    thread::sleep(REWALK_DELAY);
    match walk_once() {
        Walk::Hints(second) => Walk::Hints(better_hints(first, second)),
        // The user switched to an excluded app in between: respect that.
        Walk::Excluded => Walk::Excluded,
    }
}

/// The cursor position in global points: straight from the OS where possible,
/// otherwise through Tauri (which round-trips through the UI thread).
pub fn cursor_points(app: &AppHandle) -> Option<(f64, f64)> {
    if let Some(location) = platform::cursor_location() {
        return Some(location);
    }
    let position = app.cursor_position().ok()?;
    // Tauri scales the desktop position by the primary monitor's factor on
    // macOS; elsewhere (development builds) pixels are good enough.
    let scale = if cfg!(target_os = "macos") {
        app.primary_monitor()
            .ok()
            .flatten()
            .map_or(1.0, |monitor| monitor.scale_factor())
    } else {
        1.0
    };
    Some((
        physical_to_points(position.x, scale),
        physical_to_points(position.y, scale),
    ))
}

fn monitor_rects(app: &AppHandle) -> Vec<Rect> {
    app.available_monitors()
        .unwrap_or_default()
        .iter()
        .map(|monitor| {
            let position = monitor.position();
            let size = monitor.size();
            monitor_rect_points(
                (position.x, position.y),
                (size.width, size.height),
                monitor.scale_factor(),
            )
        })
        .collect()
}

fn main_window_in_front(app: &AppHandle) -> bool {
    app.get_webview_window(MAIN_WINDOW).is_some_and(|window| {
        window.is_visible().unwrap_or(false) && window.is_focused().unwrap_or(false)
    })
}

/// Shows a system notification. Failures are not worth surfacing.
pub fn notify(app: &AppHandle, body: &str) {
    let _ = app
        .notification()
        .builder()
        .title("postgrad")
        .body(body)
        .show();
}

/// Takes the screenshot into a temp file. Returns its path, or the reason
/// there is none as a notice for the UI.
fn screenshot(
    app: &AppHandle,
    hints: &Hints,
) -> Result<std::path::PathBuf, Option<(NoticeKind, String)>> {
    if !platform::SCREENSHOTS_SUPPORTED {
        return Err(None);
    }
    if !platform::screen_recording_granted() {
        return Err(Some((
            NoticeKind::NoScreenRecording,
            NO_SCREEN_RECORDING_NOTICE.into(),
        )));
    }
    let rect = choose_capture_rect(hints.window, &monitor_rects(app), cursor_points(app));
    let path = temp_screenshot_path();
    match platform::take_screenshot(rect, &path) {
        Ok(()) => Ok(path),
        Err(err) => {
            let _ = std::fs::remove_file(&path);
            Err(Some((
                NoticeKind::ScreenshotFailed,
                format!("Saved without a screenshot: {err}"),
            )))
        }
    }
}

/// Puts postgrad's window back after a manual capture hid it.
struct RestoreWindow<'a>(Option<&'a AppHandle>);

impl Drop for RestoreWindow<'_> {
    fn drop(&mut self) {
        if let Some(app) = self.0 {
            crate::show_main_window(app);
        }
    }
}

/// Gets postgrad out of the way for a manual capture started from its own
/// window, so the capture is of what the user was reading behind it. Returns
/// whether the app was hidden.
fn step_aside(app: &AppHandle) -> bool {
    #[cfg(target_os = "macos")]
    {
        // Hiding the app hands focus back to the previously active app.
        if app.hide().is_ok() {
            thread::sleep(HIDE_SETTLE);
            return true;
        }
        false
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (app, HIDE_SETTLE);
        false
    }
}

/// Takes one capture and stores it. Blocks for up to a few seconds: call it
/// from a worker thread.
pub fn capture(app: &AppHandle, trigger: Trigger) -> Result<Capture, CaptureError> {
    let state = app.state::<AppState>();
    let _guard = state.begin_capture().ok_or(CaptureError::Busy)?;

    let mut restore = RestoreWindow(None);
    if main_window_in_front(app) {
        match trigger {
            Trigger::Shake => {
                let err = CaptureError::OwnWindow;
                emit_notice(app, NoticeKind::OwnWindow, err.to_string());
                return Err(err);
            }
            Trigger::Manual => {
                if step_aside(app) {
                    restore.0 = Some(app);
                }
            }
        }
    }

    let hints = match gather_hints() {
        Walk::Hints(hints) => hints,
        Walk::Excluded => {
            // A sensitive app (or postgrad itself, when it could not step
            // aside): nothing is read and no screenshot is taken.
            let err = if restore.0.is_none() && main_window_in_front(app) {
                CaptureError::OwnWindow
            } else {
                CaptureError::ExcludedApp
            };
            let kind = match err {
                CaptureError::OwnWindow => NoticeKind::OwnWindow,
                _ => NoticeKind::ExcludedApp,
            };
            emit_notice(app, kind, err.to_string());
            if kind == NoticeKind::ExcludedApp {
                notify(app, "Not saved: postgrad never captures this app.");
            }
            return Err(err);
        }
    };

    let (screenshot_path, notice) = match screenshot(app, &hints) {
        Ok(path) => (Some(path), None),
        Err(notice) => (None, notice),
    };
    drop(restore);

    let new = NewCapture {
        app: hints.app,
        title: hints.title,
        url: hints.url,
        document_path: hints.document_path,
        text: hints.text,
        screenshot_path: screenshot_path.clone(),
        screenshot_bytes: None,
    };
    // With `autoProcess` on, the core starts the agent itself.
    let capture = match state.core.add_capture(new) {
        Ok(capture) => capture,
        Err(err) => {
            if let Some(path) = screenshot_path {
                let _ = std::fs::remove_file(path);
            }
            emit_notice(
                app,
                NoticeKind::Failed,
                format!("Could not save the capture: {err}"),
            );
            notify(app, &format!("Could not save the capture: {err}"));
            return Err(CaptureError::Core(err));
        }
    };

    platform::play_capture_sound();
    let message = saved_notification(&capture, notice.as_ref().map(|(kind, _)| *kind));
    if let Some((kind, text)) = notice {
        emit_notice(app, kind, text);
    }
    notify(app, &message);
    Ok(capture)
}

/// Runs [`capture`] on its own thread and forgets about it; every outcome is
/// reported through events and notifications.
pub fn capture_in_background(app: &AppHandle, trigger: Trigger) {
    let app = app.clone();
    let spawned = thread::Builder::new()
        .name("postgrad-capture".into())
        .spawn(move || {
            if let Err(err) = capture(&app, trigger) {
                eprintln!("postgrad: capture skipped: {err}");
            }
        });
    if let Err(err) = spawned {
        eprintln!("postgrad: could not start the capture thread: {err}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use postgrad_core::CaptureStatus;

    fn hints(text: &str) -> Hints {
        Hints {
            text: non_blank(Some(text.to_string())),
            ..Hints::default()
        }
    }

    #[test]
    fn thin_text_asks_for_a_second_walk() {
        assert!(needs_rewalk(&Hints::default()));
        assert!(needs_rewalk(&hints("   \n ")));
        assert!(needs_rewalk(&hints("Loading…")));
        assert!(!needs_rewalk(&hints(&"word ".repeat(100))));
    }

    #[test]
    fn the_walk_with_more_text_wins_and_gaps_are_filled() {
        let first = Hints {
            app: "Arc".into(),
            title: "Entropy - Wikipedia".into(),
            url: Some("https://en.wikipedia.org/wiki/Entropy".into()),
            window: Some(Rect::new(0.0, 25.0, 1200.0, 800.0)),
            ..hints("tiny")
        };
        let second = Hints {
            app: "Arc".into(),
            ..hints("a much longer body of text")
        };
        let best = better_hints(first.clone(), second);
        assert_eq!(best.text.as_deref(), Some("a much longer body of text"));
        assert_eq!(best.title, "Entropy - Wikipedia");
        assert_eq!(best.url, first.url);
        assert_eq!(best.window, first.window);

        // A second walk that found nothing changes nothing.
        assert_eq!(better_hints(first.clone(), Hints::default()), first);
    }

    #[test]
    fn walker_reports_window_frames_in_points() {
        let config = walker_config();
        assert_eq!(
            (config.monitor_x, config.monitor_y),
            (0.0, 0.0),
            "origin must stay at the main display's top-left"
        );
        assert_eq!((config.monitor_width, config.monitor_height), (1.0, 1.0));
        // Everything else keeps the one-shot capture defaults.
        assert_eq!(config.max_nodes, TreeWalkerConfig::default().max_nodes);
    }

    #[test]
    fn notification_title_falls_back_to_the_app_then_a_placeholder() {
        let mut capture = Capture {
            id: "c".into(),
            captured_at: "2026-01-01T00:00:00Z".into(),
            title: " Entropy ".into(),
            app: "Safari".into(),
            url: None,
            document_path: None,
            screenshot_path: None,
            chars: 0,
            status: CaptureStatus::Pending,
            error: None,
            notes: Vec::new(),
        };
        assert_eq!(display_title(&capture), "Entropy");
        capture.title = "  ".into();
        assert_eq!(display_title(&capture), "Safari");
        capture.app.clear();
        assert_eq!(display_title(&capture), "Untitled capture");
    }

    #[test]
    fn saved_notification_says_what_to_do_about_a_missing_screenshot() {
        let capture = Capture {
            id: "c".into(),
            captured_at: "2026-01-01T00:00:00Z".into(),
            title: "Entropy".into(),
            app: "Safari".into(),
            url: None,
            document_path: None,
            screenshot_path: None,
            chars: 0,
            status: CaptureStatus::Pending,
            error: None,
            notes: Vec::new(),
        };
        assert_eq!(saved_notification(&capture, None), "Saved: Entropy");
        let text = saved_notification(&capture, Some(NoticeKind::NoScreenRecording));
        assert!(text.starts_with("Saved \u{201c}Entropy\u{201d}, but without a screenshot"));
        for step in ["Open postgrad", "switch postgrad on", "restart postgrad"] {
            assert!(text.contains(step), "{step}: {text}");
        }
        let text = saved_notification(&capture, Some(NoticeKind::ScreenshotFailed));
        assert!(text.contains("could not be taken"));
        assert!(!text.contains("Screen Recording"));
        assert!(NO_SCREEN_RECORDING_NOTICE.contains("Screen Recording"));
    }

    #[test]
    fn errors_read_as_sentences_for_the_ui() {
        assert_eq!(
            CaptureError::Busy.to_string(),
            "a capture is already in progress"
        );
        assert!(CaptureError::ExcludedApp
            .to_string()
            .starts_with("not saved"));
        assert_eq!(
            CaptureError::Core(postgrad_core::Error::AgentBusy).to_string(),
            "an agent run is already in progress"
        );
    }
}
