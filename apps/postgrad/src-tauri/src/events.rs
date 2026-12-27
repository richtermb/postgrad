//! Names and payloads of the events sent to the webview, and the bridge that
//! forwards every core [`Event`] to it.

use postgrad_core::Event;
use serde::Serialize;
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter};

pub const CAPTURE_CREATED: &str = "capture:created";
pub const CAPTURE_UPDATED: &str = "capture:updated";
pub const CAPTURE_DELETED: &str = "capture:deleted";
/// A capture was not taken, or was taken without its screenshot. See [`Notice`].
pub const CAPTURE_NOTICE: &str = "capture:notice";
pub const AGENT_RUN: &str = "agent:run";
pub const AGENT_LOG: &str = "agent:log";
pub const VAULT_CHANGED: &str = "vault:changed";
pub const SETTINGS_CHANGED: &str = "settings:changed";
pub const SHAKE_PROGRESS: &str = "shake:progress";
pub const SHAKE_TRIGGERED: &str = "shake:triggered";

/// The frontend event name and payload for a core event.
pub fn frontend_event(event: &Event) -> (&'static str, Value) {
    // Core types serialize infallibly (plain structs of strings and numbers).
    let value = |payload: &dyn erased::Payload| payload.to_value();
    match event {
        Event::CaptureCreated(capture) => (CAPTURE_CREATED, value(capture)),
        Event::CaptureUpdated(capture) => (CAPTURE_UPDATED, value(capture)),
        Event::CaptureDeleted { id } => (CAPTURE_DELETED, json!({ "id": id })),
        Event::AgentRunUpdated(run) => (AGENT_RUN, value(run)),
        Event::AgentLog { run_id, line } => (AGENT_LOG, json!({ "runId": run_id, "line": line })),
        Event::VaultChanged => (VAULT_CHANGED, Value::Null),
        Event::SettingsChanged(settings) => (SETTINGS_CHANGED, value(settings)),
    }
}

mod erased {
    use serde::Serialize;
    use serde_json::Value;

    pub trait Payload {
        fn to_value(&self) -> Value;
    }

    impl<T: Serialize> Payload for T {
        fn to_value(&self) -> Value {
            serde_json::to_value(self).unwrap_or(Value::Null)
        }
    }
}

/// Sends a core event to the webview.
pub fn forward(app: &AppHandle, event: &Event) {
    let (name, payload) = frontend_event(event);
    let _ = app.emit(name, payload);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum NoticeKind {
    /// The focused app is on the never-capture list (password managers…).
    ExcludedApp,
    /// The shake happened over postgrad's own window.
    OwnWindow,
    /// Saved without a screenshot: the Screen Recording permission is missing.
    NoScreenRecording,
    /// Saved without a screenshot: taking it failed.
    ScreenshotFailed,
    /// The capture could not be stored.
    Failed,
}

/// Payload of [`CAPTURE_NOTICE`]: `{ "kind": "...", "message": "..." }`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Notice {
    pub kind: NoticeKind,
    pub message: String,
}

pub fn emit_notice(app: &AppHandle, kind: NoticeKind, message: impl Into<String>) {
    let notice = Notice {
        kind,
        message: message.into(),
    };
    let _ = app.emit(CAPTURE_NOTICE, notice);
}

#[cfg(test)]
mod tests {
    use super::*;
    use postgrad_core::{Capture, CaptureStatus};

    fn capture() -> Capture {
        Capture {
            id: "20260101T000000-0000000001".into(),
            captured_at: "2026-01-01T00:00:00Z".into(),
            title: "Entropy".into(),
            app: "Safari".into(),
            url: Some("https://en.wikipedia.org/wiki/Entropy".into()),
            document_path: None,
            screenshot_path: Some("/vault/inbox/a.jpg".into()),
            chars: 12,
            status: CaptureStatus::Pending,
            error: None,
        }
    }

    #[test]
    fn capture_events_carry_the_capture_in_camel_case() {
        let (name, payload) = frontend_event(&Event::CaptureCreated(capture()));
        assert_eq!(name, "capture:created");
        assert_eq!(payload["capturedAt"], "2026-01-01T00:00:00Z");
        assert_eq!(payload["screenshotPath"], "/vault/inbox/a.jpg");
        assert_eq!(payload["status"], "pending");

        let (name, payload) = frontend_event(&Event::CaptureUpdated(capture()));
        assert_eq!(name, "capture:updated");
        assert_eq!(payload["id"], "20260101T000000-0000000001");
    }

    #[test]
    fn small_events_have_the_documented_shapes() {
        let (name, payload) = frontend_event(&Event::CaptureDeleted { id: "c1".into() });
        assert_eq!((name, payload), ("capture:deleted", json!({ "id": "c1" })));

        let (name, payload) = frontend_event(&Event::AgentLog {
            run_id: "r1".into(),
            line: "Writing concepts/entropy.md".into(),
        });
        assert_eq!(name, "agent:log");
        assert_eq!(
            payload,
            json!({ "runId": "r1", "line": "Writing concepts/entropy.md" })
        );

        let (name, payload) = frontend_event(&Event::VaultChanged);
        assert_eq!((name, payload), ("vault:changed", Value::Null));
    }

    #[test]
    fn settings_and_run_events_use_their_own_names() {
        let dir = tempfile::tempdir().unwrap();
        let settings = crate::testutil::open_core(dir.path()).get_settings();
        let (name, payload) = frontend_event(&Event::SettingsChanged(settings.clone()));
        assert_eq!(name, "settings:changed");
        assert_eq!(payload["vaultPath"], settings.vault_path.as_str());
        assert!(payload["shakeEnabled"].is_boolean());
    }

    #[test]
    fn notices_serialize_for_the_ui() {
        let notice = Notice {
            kind: NoticeKind::NoScreenRecording,
            message: "m".into(),
        };
        assert_eq!(
            serde_json::to_value(notice).unwrap(),
            json!({ "kind": "noScreenRecording", "message": "m" })
        );
    }
}
