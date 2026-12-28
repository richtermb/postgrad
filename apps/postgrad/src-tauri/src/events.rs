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
/// A tutor session was created or changed; the payload is the session.
pub const TUTOR_SESSION: &str = "tutor:session";
/// The tutor's message in progress: `{ sessionId, messageId, text }`, with
/// `text` everything written so far.
pub const TUTOR_DELTA: &str = "tutor:delta";
/// What the agent of a graph chat turn is doing to the vault right now:
/// `{ sessionId, line }` ("Editing concepts/x.md"). Transient: these lines
/// are not messages and are not stored.
pub const TUTOR_ACTIVITY: &str = "tutor:activity";
/// A message of a tutor session is final: `{ sessionId, message }`.
pub const TUTOR_MESSAGE: &str = "tutor:message";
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
        Event::TutorSessionUpdated(session) => (TUTOR_SESSION, value(session)),
        Event::TutorDelta {
            session_id,
            message_id,
            text,
        } => (
            TUTOR_DELTA,
            json!({ "sessionId": session_id, "messageId": message_id, "text": text }),
        ),
        Event::TutorActivity { session_id, line } => (
            TUTOR_ACTIVITY,
            json!({ "sessionId": session_id, "line": line }),
        ),
        Event::TutorMessageAdded {
            session_id,
            message,
        } => (
            TUTOR_MESSAGE,
            json!({ "sessionId": session_id, "message": value(message) }),
        ),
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

impl NoticeKind {
    /// What the user can do about the notice from inside the app.
    pub fn action(self) -> Option<NoticeAction> {
        match self {
            Self::NoScreenRecording => Some(NoticeAction::GrantScreenRecording),
            _ => None,
        }
    }
}

/// A fix the UI can offer as a button on a notice.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum NoticeAction {
    /// Call `request_permission({ kind: "screenRecording" })`, then, once
    /// the permission is switched on, `restart_app`.
    GrantScreenRecording,
}

/// Payload of [`CAPTURE_NOTICE`]:
/// `{ "kind": "...", "message": "...", "action": "grantScreenRecording" | null }`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Notice {
    pub kind: NoticeKind,
    pub message: String,
    pub action: Option<NoticeAction>,
}

impl Notice {
    pub fn new(kind: NoticeKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
            action: kind.action(),
        }
    }
}

pub fn emit_notice(app: &AppHandle, kind: NoticeKind, message: impl Into<String>) {
    let _ = app.emit(CAPTURE_NOTICE, Notice::new(kind, message));
}

#[cfg(test)]
mod tests {
    use super::*;
    use postgrad_core::{
        AgentKind, Capture, CaptureStatus, TutorKind, TutorMessage, TutorRole, TutorSession,
        TutorSkill, TutorStatus,
    };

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
            notes: vec!["concepts/entropy".into()],
        }
    }

    #[test]
    fn capture_events_carry_the_capture_in_camel_case() {
        let (name, payload) = frontend_event(&Event::CaptureCreated(capture()));
        assert_eq!(name, "capture:created");
        assert_eq!(payload["capturedAt"], "2026-01-01T00:00:00Z");
        assert_eq!(payload["screenshotPath"], "/vault/inbox/a.jpg");
        assert_eq!(payload["status"], "pending");
        assert_eq!(payload["title"], "Entropy");
        assert_eq!(payload["notes"], json!(["concepts/entropy"]));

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
    fn tutor_events_have_the_documented_names_and_shapes() {
        let session = TutorSession {
            id: "s1".into(),
            kind: TutorKind::Curator,
            title: "Entropy".into(),
            topic: "Entropy".into(),
            note_ids: vec!["concepts/entropy".into()],
            agent: AgentKind::Claude,
            created_at: "2026-01-01T00:00:00Z".into(),
            updated_at: "2026-01-01T00:01:00Z".into(),
            status: TutorStatus::Thinking,
            target_level: 4,
            skills: vec![TutorSkill {
                name: "Definition".into(),
                level: 2,
                note: Some("concepts/entropy".into()),
                focus: true,
            }],
            overall: 0.5,
            completed: false,
            error: None,
        };
        let (name, payload) = frontend_event(&Event::TutorSessionUpdated(session));
        assert_eq!(name, "tutor:session");
        assert_eq!(
            payload,
            json!({
                "id": "s1",
                "kind": "curator",
                "title": "Entropy",
                "topic": "Entropy",
                "noteIds": ["concepts/entropy"],
                "agent": "claude",
                "createdAt": "2026-01-01T00:00:00Z",
                "updatedAt": "2026-01-01T00:01:00Z",
                "status": "thinking",
                "targetLevel": 4,
                "skills": [
                    { "name": "Definition", "level": 2, "note": "concepts/entropy", "focus": true }
                ],
                "overall": 0.5,
                "completed": false,
                "error": null
            })
        );

        let (name, payload) = frontend_event(&Event::TutorDelta {
            session_id: "s1".into(),
            message_id: "m2".into(),
            text: "What is".into(),
        });
        assert_eq!(name, "tutor:delta");
        assert_eq!(
            payload,
            json!({ "sessionId": "s1", "messageId": "m2", "text": "What is" })
        );

        let (name, payload) = frontend_event(&Event::TutorActivity {
            session_id: "s1".into(),
            line: "Editing concepts/entropy.md".into(),
        });
        assert_eq!(name, "tutor:activity");
        assert_eq!(
            payload,
            json!({ "sessionId": "s1", "line": "Editing concepts/entropy.md" })
        );

        let (name, payload) = frontend_event(&Event::TutorMessageAdded {
            session_id: "s1".into(),
            message: TutorMessage {
                id: "m2".into(),
                role: TutorRole::Tutor,
                text: "What is entropy?".into(),
                created_at: "2026-01-01T00:01:00Z".into(),
            },
        });
        assert_eq!(name, "tutor:message");
        assert_eq!(
            payload,
            json!({
                "sessionId": "s1",
                "message": {
                    "id": "m2",
                    "role": "tutor",
                    "text": "What is entropy?",
                    "createdAt": "2026-01-01T00:01:00Z"
                }
            })
        );
    }

    #[test]
    fn notices_serialize_for_the_ui() {
        assert_eq!(
            serde_json::to_value(Notice::new(NoticeKind::NoScreenRecording, "m")).unwrap(),
            json!({
                "kind": "noScreenRecording",
                "message": "m",
                "action": "grantScreenRecording"
            })
        );
        // Only the missing permission has a one-click fix.
        for kind in [
            NoticeKind::ExcludedApp,
            NoticeKind::OwnWindow,
            NoticeKind::ScreenshotFailed,
            NoticeKind::Failed,
        ] {
            let json = serde_json::to_value(Notice::new(kind, "m")).unwrap();
            assert!(json["action"].is_null(), "{kind:?}");
            assert!(json.as_object().unwrap().contains_key("action"));
        }
    }
}
