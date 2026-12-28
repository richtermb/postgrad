use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};

use serde::Serialize;

use crate::agent::AgentRun;
use crate::capture::Capture;
use crate::settings::Settings;
use crate::tutor::{TutorMessage, TutorSession};

/// Everything the UI needs to hear about without polling.
///
/// Serialized as `{"type": "captureCreated", "payload": {...}}`.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(
    tag = "type",
    content = "payload",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Event {
    CaptureCreated(Capture),
    CaptureUpdated(Capture),
    CaptureDeleted {
        id: String,
    },
    AgentRunUpdated(AgentRun),
    /// One human-readable progress line from the running agent.
    AgentLog {
        run_id: String,
        line: String,
    },
    /// Notes or cards on disk changed: refetch graph, notes and due cards.
    VaultChanged,
    SettingsChanged(Settings),
    /// A tutor session was created or changed (status, skill map, error).
    TutorSessionUpdated(TutorSession),
    /// The tutor's message in progress. `text` is everything written so far
    /// (not an increment), without the skill map block; the finished message
    /// arrives as `TutorMessageAdded` with the same `message_id`.
    TutorDelta {
        session_id: String,
        message_id: String,
        text: String,
    },
    /// What the agent of a graph chat turn is doing to the vault right now
    /// ("Editing concepts/x.md"). Transient: not stored with the session.
    TutorActivity {
        session_id: String,
        line: String,
    },
    /// A message of a tutor session is final: the user's as soon as it is
    /// sent, the tutor's when its turn ends.
    TutorMessageAdded {
        session_id: String,
        message: TutorMessage,
    },
}

type Listener = Arc<dyn Fn(&Event) + Send + Sync>;

#[derive(Default)]
pub(crate) struct EventBus {
    listeners: Mutex<Vec<Listener>>,
    channels: Mutex<Vec<Sender<Event>>>,
}

impl EventBus {
    pub fn on_event(&self, listener: impl Fn(&Event) + Send + Sync + 'static) {
        self.listeners.lock().unwrap().push(Arc::new(listener));
    }

    pub fn subscribe(&self) -> Receiver<Event> {
        let (tx, rx) = channel();
        self.channels.lock().unwrap().push(tx);
        rx
    }

    pub fn emit(&self, event: Event) {
        // Clone the listener list so a listener may call back into the facade
        // (or register another listener) without deadlocking.
        let listeners: Vec<Listener> = self.listeners.lock().unwrap().clone();
        for listener in listeners {
            listener(&event);
        }
        self.channels
            .lock()
            .unwrap()
            .retain(|tx| tx.send(event.clone()).is_ok());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn delivers_to_callbacks_and_channels_and_drops_dead_receivers() {
        let bus = EventBus::default();
        let count = Arc::new(AtomicUsize::new(0));
        let c = count.clone();
        bus.on_event(move |_| {
            c.fetch_add(1, Ordering::SeqCst);
        });
        let rx = bus.subscribe();
        let dead = bus.subscribe();
        drop(dead);
        bus.emit(Event::VaultChanged);
        bus.emit(Event::CaptureDeleted { id: "a".into() });
        assert_eq!(count.load(Ordering::SeqCst), 2);
        assert_eq!(rx.try_iter().count(), 2);
        assert_eq!(bus.channels.lock().unwrap().len(), 1);
    }

    #[test]
    fn event_json_shape() {
        let json = serde_json::to_value(Event::AgentLog {
            run_id: "r1".into(),
            line: "Writing concepts/entropy.md".into(),
        })
        .unwrap();
        assert_eq!(json["type"], "agentLog");
        assert_eq!(json["payload"]["runId"], "r1");
        let json = serde_json::to_value(Event::VaultChanged).unwrap();
        assert_eq!(json["type"], "vaultChanged");
        let json = serde_json::to_value(Event::TutorDelta {
            session_id: "s1".into(),
            message_id: "m1".into(),
            text: "What".into(),
        })
        .unwrap();
        assert_eq!(json["type"], "tutorDelta");
        let activity = serde_json::to_value(Event::TutorActivity {
            session_id: "s1".into(),
            line: "Editing concepts/a.md".into(),
        })
        .unwrap();
        assert_eq!(
            activity,
            serde_json::json!({
                "type": "tutorActivity",
                "payload": { "sessionId": "s1", "line": "Editing concepts/a.md" }
            })
        );
        assert_eq!(
            json["payload"],
            serde_json::json!({ "sessionId": "s1", "messageId": "m1", "text": "What" })
        );
    }
}
