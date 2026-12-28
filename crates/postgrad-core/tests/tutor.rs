//! End-to-end tests of the tutor sessions of the `Postgrad` facade, with
//! shell scripts standing in for the agent CLIs.
#![cfg(unix)]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use postgrad_core::{
    AgentKind, DetectedAgents, Error, Event, Postgrad, TutorKind, TutorRole, TutorSession,
    TutorStatus,
};

/// A fake `claude` for tutor turns. Every invocation records its arguments
/// in `.postgrad/fake-turn-<n>` and prints a stream-json turn: `init` with
/// the session id, partial text deltas, the complete assistant message (with
/// a skill map block) and the result. What it says depends on the user's
/// text (the last argument):
/// - opening turn (no `--resume`): first question, map with level 0
/// - `fail`: exits 1 with an error on stderr
/// - `slow`: starts answering, then hangs
/// - `bad`: answers with a skill map that is not valid JSON
/// - anything else: answers and raises the level to 3
const FAKE_CLAUDE: &str = r#"#!/bin/sh
n=$(ls .postgrad | grep -c '^fake-turn-')
printf '%s\n' "$@" > ".postgrad/fake-turn-$n"
resumed=no
for arg; do
  last=$arg
  [ "$arg" = "--resume" ] && resumed=yes
done
delta() {
  printf '{"type":"stream_event","event":{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"%s"}},"session_id":"sess-42","parent_tool_use_id":null}\n' "$1"
}
message() {
  printf '{"type":"assistant","message":{"role":"assistant","content":[{"type":"text","text":"%s"}]},"parent_tool_use_id":null,"session_id":"sess-42"}\n' "$1"
  printf '{"type":"result","subtype":"success","is_error":false,"result":"%s","session_id":"sess-42"}\n' "$1"
}
map() {
  printf '```skillmap\\n{\\"skills\\":[{\\"name\\":\\"Definition\\",\\"level\\":%s,\\"note\\":\\"concepts/entropy\\",\\"focus\\":true},{\\"name\\":\\"Second law\\",\\"level\\":0,\\"note\\":null,\\"focus\\":false}],\\"targetLevel\\":4,\\"completed\\":false}\\n```' "$1"
}
echo '{"type":"system","subtype":"init","session_id":"sess-42","model":"fake-model"}'
if [ "$resumed" = no ]; then
  delta 'A few questions first.\n\n'
  delta 'What is **entropy**?'
  delta '\n\n``'
  delta '`skill'
  delta 'map\n{\"skills\":[{\"name\":\"Defin'
  delta 'ition\",\"level\":0'
  message "A few questions first.\\n\\nWhat is **entropy**?\\n\\n$(map 0)"
  exit 0
fi
case "$last" in
  fail)
    echo 'Error: boom' >&2
    exit 1
    ;;
  slow)
    delta 'Let me think'
    sleep 30
    ;;
  bad)
    delta 'Not quite.'
    message 'Not quite. Why?\n\n```skillmap\n{\"skills\":[{\"name\":\n```'
    ;;
  *)
    delta 'Right. '
    delta 'And why does it increase?'
    message "Right. And why does it increase?\\n\\n$(map 3)"
    ;;
esac
"#;

/// A fake `codex`: `thread.started`, then one complete agent message.
const FAKE_CODEX: &str = r#"#!/bin/sh
n=$(ls .postgrad | grep -c '^fake-turn-')
printf '%s\n' "$@" > ".postgrad/fake-turn-$n"
echo '{"type":"thread.started","thread_id":"thread-7"}'
echo '{"type":"turn.started"}'
echo '{"type":"item.completed","item":{"id":"item_0","type":"reasoning","text":"reading the notes"}}'
printf '%s\n' '{"type":"item.completed","item":{"id":"item_1","type":"agent_message","text":"What is a bit?\n\n```skillmap\n{\"skills\":[{\"name\":\"Bit\",\"level\":1,\"note\":null,\"focus\":true}],\"targetLevel\":5,\"completed\":false}\n```"}}'
echo '{"type":"turn.completed","usage":{"input_tokens":1,"cached_input_tokens":0,"output_tokens":1,"reasoning_output_tokens":0}}'
"#;

struct Env {
    dir: tempfile::TempDir,
    app: Postgrad,
    events: Receiver<Event>,
}

impl Env {
    fn vault_dir(&self) -> PathBuf {
        self.dir.path().join("vault")
    }

    fn install(&self, kind: AgentKind, script: &str) {
        let path = self.dir.path().join("bin").join(kind.binary_name());
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, script).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        let path = Some(path.to_string_lossy().into_owned());
        self.app.set_agent_paths(Some(match kind {
            AgentKind::Claude => DetectedAgents {
                claude: path,
                codex: None,
            },
            AgentKind::Codex => DetectedAgents {
                claude: None,
                codex: path,
            },
        }));
    }

    /// The arguments of the n-th invocation of the fake agent.
    fn turn_args(&self, n: usize) -> Vec<String> {
        let raw =
            fs::read_to_string(self.vault_dir().join(format!(".postgrad/fake-turn-{n}"))).unwrap();
        // One argument per line, except that arguments may contain newlines:
        // good enough to look for flags and the last line.
        raw.lines().map(str::to_string).collect()
    }

    fn session_file(&self, id: &str) -> serde_json::Value {
        let path = self.vault_dir().join(format!(".postgrad/tutor/{id}.json"));
        serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
    }

    /// Waits for an event matching the predicate; returns everything seen.
    fn wait_for(&self, what: &str, pred: impl Fn(&Event) -> bool) -> Vec<Event> {
        let deadline = Instant::now() + Duration::from_secs(20);
        let mut seen = Vec::new();
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.events.recv_timeout(left) {
                Ok(event) => {
                    let done = pred(&event);
                    seen.push(event);
                    if done {
                        return seen;
                    }
                }
                Err(_) => panic!("timed out waiting for {what}; saw {seen:#?}"),
            }
        }
    }

    /// Waits until the tutor's turn is over; returns the tutor's events.
    fn wait_for_turn_end(&self) -> Vec<Event> {
        let mut events = self.wait_for("the tutor's turn to end", |event| {
            matches!(event, Event::TutorSessionUpdated(s) if s.status != TutorStatus::Thinking)
        });
        // A changed skill map is announced right after.
        std::thread::sleep(Duration::from_millis(50));
        events.extend(self.events.try_iter());
        events
    }

    fn start_on_entropy(&self) -> TutorSession {
        let session = self
            .app
            .tutor_start(
                TutorKind::Tutor,
                None,
                vec!["concepts/entropy".into()],
                None,
            )
            .unwrap();
        self.wait_for_turn_end();
        session
    }
}

/// A fresh app with a vault holding two notes and the fake `claude`.
fn env() -> Env {
    let dir = tempfile::tempdir().unwrap();
    let config_dir = dir.path().join("config");
    fs::create_dir_all(&config_dir).unwrap();
    fs::write(
        config_dir.join("config.json"),
        serde_json::json!({ "vaultPath": dir.path().join("vault") }).to_string(),
    )
    .unwrap();
    let app = Postgrad::open(&config_dir).unwrap();
    let vault = dir.path().join("vault");
    fs::write(
        vault.join("concepts/entropy.md"),
        "---\ntitle: Entropy\n---\n\n# Entropy\n\nDisorder. See [[Bit]].\n",
    )
    .unwrap();
    fs::write(vault.join("concepts/bit.md"), "# Bit\n\nA unit.\n").unwrap();
    let events = app.subscribe();
    let env = Env { dir, app, events };
    env.install(AgentKind::Claude, FAKE_CLAUDE);
    env
}

fn deltas(events: &[Event]) -> Vec<(&str, &str)> {
    events
        .iter()
        .filter_map(|event| match event {
            Event::TutorDelta {
                message_id, text, ..
            } => Some((message_id.as_str(), text.as_str())),
            _ => None,
        })
        .collect()
}

#[test]
fn first_turn_streams_the_question_and_builds_the_skill_map() {
    let env = env();
    let session = env
        .app
        .tutor_start(
            TutorKind::Tutor,
            None,
            vec!["Concepts/Entropy.md".into()],
            None,
        )
        .unwrap();
    // Returned at once, before the tutor has said anything.
    assert_eq!(session.status, TutorStatus::Thinking);
    assert_eq!(session.title, "Entropy");
    assert_eq!(session.topic, "Entropy");
    assert_eq!(session.note_ids, ["concepts/entropy"]);
    assert_eq!(session.agent, AgentKind::Claude);
    assert_eq!(session.target_level, 4);
    assert!(session.skills.is_empty());
    assert_eq!(session.overall, 0.0);
    assert!(!session.completed);
    assert_eq!(session.error, None);

    let events = env.wait_for_turn_end();

    // Order: thinking, the growing message, the final message, idle.
    assert_eq!(events[0], Event::TutorSessionUpdated(session.clone()));
    let deltas = deltas(&events);
    assert_eq!(
        deltas.iter().map(|(_, text)| *text).collect::<Vec<_>>(),
        [
            "A few questions first.",
            "A few questions first.\n\nWhat is **entropy**?"
        ],
        "cumulative text, and nothing of the skill map block"
    );
    for (_, text) in &deltas {
        assert!(!text.contains("```") && !text.contains("skill"), "{text}");
    }
    let last_delta = events
        .iter()
        .rposition(|e| matches!(e, Event::TutorDelta { .. }))
        .unwrap();
    let Event::TutorMessageAdded {
        session_id,
        message,
    } = &events[last_delta + 1]
    else {
        panic!("expected the final message after the deltas: {events:#?}");
    };
    assert_eq!(session_id, &session.id);
    assert_eq!(message.role, TutorRole::Tutor);
    assert_eq!(
        message.text,
        "A few questions first.\n\nWhat is **entropy**?"
    );
    assert_eq!(message.id, deltas[0].0, "deltas carry the message's id");
    let Event::TutorSessionUpdated(done) = &events[last_delta + 2] else {
        panic!("expected the session update after the message: {events:#?}");
    };
    assert_eq!(done.status, TutorStatus::Idle);
    assert_eq!(done.skills.len(), 2);
    assert_eq!(done.skills[0].name, "Definition");
    assert_eq!(done.skills[0].level, 0);
    assert_eq!(done.skills[0].note.as_deref(), Some("concepts/entropy"));
    assert!(done.skills[0].focus);
    assert_eq!(done.skills[1].note, None);
    assert_eq!(done.overall, 0.0);
    assert_eq!(events[last_delta + 3], Event::VaultChanged);
    assert_eq!(events.len(), last_delta + 4);

    // The command line: read-only, the tutor prompt, the kickoff, no resume.
    let args = env.turn_args(0);
    for flag in [
        "-p",
        "stream-json",
        "--verbose",
        "--include-partial-messages",
        "--append-system-prompt",
        "--allowedTools",
        "Read",
        "Glob",
        "Grep",
        "Read,Glob,Grep",
    ] {
        assert!(args.iter().any(|a| a == flag), "{flag} missing: {args:?}");
    }
    for forbidden in ["--resume", "Write", "Edit", "--permission-mode"] {
        assert!(!args.iter().any(|a| a == forbidden), "{forbidden}");
    }
    assert!(args.iter().any(|a| a == "- Topic: Entropy"));
    assert!(args.iter().any(|a| a == "  - `concepts/entropy.md`"));
    assert_eq!(args[args.len() - 2..], ["--", "Begin the session."]);

    // Persisted: session, message, the agent's own session id.
    let file = env.session_file(&session.id);
    assert_eq!(file["agentSessionId"], "sess-42");
    assert_eq!(file["session"]["status"], "idle");
    assert_eq!(file["session"]["skills"][0]["name"], "Definition");
    assert_eq!(file["messages"].as_array().unwrap().len(), 1);
    assert_eq!(file["messages"][0]["role"], "tutor");

    let transcript = env.app.tutor_get_session(&session.id).unwrap();
    assert_eq!(&transcript.session, done);
    assert_eq!(transcript.messages, std::slice::from_ref(message));
    assert_eq!(env.app.tutor_list_sessions(), std::slice::from_ref(done));
}

#[test]
fn second_turn_resumes_the_agent_session_and_raises_mastery() {
    let env = env();
    let session = env.start_on_entropy();
    assert_eq!(
        env.app
            .get_graph()
            .unwrap()
            .nodes
            .iter()
            .map(|n| (n.id.as_str(), n.mastery))
            .collect::<Vec<_>>(),
        [("concepts/bit", None), ("concepts/entropy", Some(0))]
    );

    let sent = env
        .app
        .tutor_send(&session.id, "  It measures disorder.  ", &[])
        .unwrap();
    assert_eq!(sent.role, TutorRole::User);
    assert_eq!(sent.text, "It measures disorder.");
    let events = env.wait_for_turn_end();

    assert_eq!(
        events[0],
        Event::TutorMessageAdded {
            session_id: session.id.clone(),
            message: sent.clone()
        }
    );
    assert!(
        matches!(&events[1], Event::TutorSessionUpdated(s) if s.status == TutorStatus::Thinking)
    );
    assert_eq!(
        deltas(&events)
            .iter()
            .map(|(_, text)| *text)
            .collect::<Vec<_>>(),
        ["Right.", "Right. And why does it increase?"]
    );
    let reply = events
        .iter()
        .find_map(|event| match event {
            Event::TutorMessageAdded { message, .. } if message.role == TutorRole::Tutor => {
                Some(message.clone())
            }
            _ => None,
        })
        .unwrap();
    assert_eq!(reply.text, "Right. And why does it increase?");
    let done = events
        .iter()
        .rev()
        .find_map(|event| match event {
            Event::TutorSessionUpdated(session) => Some(session.clone()),
            _ => None,
        })
        .unwrap();
    assert_eq!(done.status, TutorStatus::Idle);
    assert_eq!(done.skills[0].level, 3);
    // (min(3,4) + min(0,4)) / (2 * 4)
    assert_eq!(done.overall, 0.375);
    assert!(done.updated_at >= done.created_at);
    assert_eq!(events.last(), Some(&Event::VaultChanged));

    // The second process resumed the first one's session.
    let args = env.turn_args(1);
    let resume = args.iter().position(|a| a == "--resume").unwrap();
    assert_eq!(args[resume + 1], "sess-42");
    assert!(args.iter().any(|a| a == "--append-system-prompt"));
    assert_eq!(args[args.len() - 2..], ["--", "It measures disorder."]);

    // Conversation so far, in order.
    let transcript = env.app.tutor_get_session(&session.id).unwrap();
    assert_eq!(
        transcript
            .messages
            .iter()
            .map(|m| m.role)
            .collect::<Vec<_>>(),
        [TutorRole::Tutor, TutorRole::User, TutorRole::Tutor]
    );

    // Mastery on the graph and on the note.
    let graph = env.app.get_graph().unwrap();
    let node = |id: &str| graph.nodes.iter().find(|n| n.id == id).unwrap();
    assert_eq!(node("concepts/entropy").mastery, Some(3));
    assert_eq!(node("concepts/bit").mastery, None);
    assert_eq!(
        env.app.get_note("concepts/entropy").unwrap().mastery,
        Some(3)
    );
    assert_eq!(env.app.get_note("concepts/bit").unwrap().mastery, None);

    // The raw log holds both turns.
    let log = fs::read_to_string(
        env.vault_dir()
            .join(format!(".postgrad/tutor/{}.log", session.id)),
    )
    .unwrap();
    assert_eq!(log.matches("\n[postgrad] finished successfully").count(), 2);
    assert_eq!(log.matches("$ cd ").count(), 2);
}

#[test]
fn only_one_turn_per_session_and_cancel_returns_to_idle() {
    let env = env();
    let session = env.start_on_entropy();
    let before = env.app.tutor_get_session(&session.id).unwrap();

    let sent = env.app.tutor_send(&session.id, "slow", &[]).unwrap();
    env.wait_for(
        "the tutor to start answering",
        |event| matches!(event, Event::TutorDelta { text, .. } if text == "Let me think"),
    );
    assert!(matches!(
        env.app.tutor_send(&session.id, "again", &[]),
        Err(Error::TutorBusy)
    ));
    // The vault cannot be switched away under a running turn.
    let mut settings = env.app.get_settings();
    settings.vault_path = env.dir.path().join("other").to_string_lossy().into_owned();
    assert!(matches!(
        env.app.set_settings(settings),
        Err(Error::TutorBusy)
    ));

    let started = Instant::now();
    assert!(env.app.tutor_cancel(&session.id));
    let events = env.wait_for_turn_end();
    assert!(started.elapsed() < Duration::from_secs(10));
    let Some(Event::TutorSessionUpdated(after)) = events
        .iter()
        .rev()
        .find(|event| matches!(event, Event::TutorSessionUpdated(_)))
    else {
        panic!("no session update: {events:#?}");
    };
    assert_eq!(after.status, TutorStatus::Idle);
    assert_eq!(after.error, None);
    assert_eq!(after.skills, before.session.skills);
    // The half-written reply is dropped; the user's message stays.
    assert!(!events.iter().any(
        |e| matches!(e, Event::TutorMessageAdded { message, .. } if message.role == TutorRole::Tutor)
    ));
    let transcript = env.app.tutor_get_session(&session.id).unwrap();
    assert_eq!(transcript.messages.len(), 2);
    assert_eq!(transcript.messages[1], sent);
    assert!(!env.app.tutor_cancel(&session.id), "nothing left to cancel");

    // And the conversation carries on.
    env.app.tutor_send(&session.id, "disorder", &[]).unwrap();
    env.wait_for_turn_end();
    assert_eq!(
        env.app
            .tutor_get_session(&session.id)
            .unwrap()
            .messages
            .len(),
        4
    );
}

#[test]
fn failed_turn_is_reported_and_the_next_message_resumes() {
    let env = env();
    let session = env.start_on_entropy();

    env.app.tutor_send(&session.id, "fail", &[]).unwrap();
    let events = env.wait_for_turn_end();
    let Some(Event::TutorSessionUpdated(failed)) = events.last() else {
        panic!("{events:#?}");
    };
    assert_eq!(failed.status, TutorStatus::Failed);
    assert_eq!(
        failed.error.as_deref(),
        Some("the agent exited with status 1: Error: boom")
    );
    assert_eq!(failed.skills.len(), 2, "the map survives a failed turn");
    assert_eq!(env.session_file(&session.id)["agentSessionId"], "sess-42");

    env.app.tutor_send(&session.id, "disorder", &[]).unwrap();
    let events = env.wait_for_turn_end();
    assert!(events
        .iter()
        .any(|e| matches!(e, Event::TutorSessionUpdated(s) if s.status == TutorStatus::Idle && s.error.is_none())));
    let args = env.turn_args(2);
    assert!(args.windows(2).any(|w| w == ["--resume", "sess-42"]));
    assert_eq!(args.last().unwrap(), "disorder");
}

#[test]
fn timeout_fails_the_turn() {
    let env = env();
    let session = env.start_on_entropy();
    env.app.set_tutor_timeout(Duration::from_millis(400));
    env.app.tutor_send(&session.id, "slow", &[]).unwrap();
    let events = env.wait_for_turn_end();
    let Some(Event::TutorSessionUpdated(failed)) = events.last() else {
        panic!("{events:#?}");
    };
    assert_eq!(failed.status, TutorStatus::Failed);
    assert!(failed.error.as_deref().unwrap().contains("timed out"));
}

#[test]
fn malformed_skill_map_keeps_the_text_and_the_old_map() {
    let env = env();
    let session = env.start_on_entropy();
    let before = env.app.tutor_get_session(&session.id).unwrap().session;

    env.app.tutor_send(&session.id, "bad", &[]).unwrap();
    let events = env.wait_for_turn_end();
    let reply = events
        .iter()
        .find_map(|event| match event {
            Event::TutorMessageAdded { message, .. } if message.role == TutorRole::Tutor => {
                Some(message.text.as_str())
            }
            _ => None,
        })
        .unwrap();
    assert_eq!(reply, "Not quite. Why?");
    let after = env.app.tutor_get_session(&session.id).unwrap().session;
    assert_eq!(after.status, TutorStatus::Idle);
    assert_eq!(after.skills, before.skills);
    assert_eq!(after.overall, before.overall);
    // Unchanged map: the graph has nothing to refetch.
    assert!(!events.contains(&Event::VaultChanged));
    let log = fs::read_to_string(
        env.vault_dir()
            .join(format!(".postgrad/tutor/{}.log", session.id)),
    )
    .unwrap();
    assert!(log.contains("[postgrad] ignored a skill map that could not be read"));
}

#[test]
fn start_validates_its_input() {
    let env = env();
    assert!(matches!(
        env.app.tutor_start(TutorKind::Tutor, None, vec![], None),
        Err(Error::Invalid(_))
    ));
    assert!(matches!(
        env.app
            .tutor_start(TutorKind::Tutor, Some("   ".into()), vec![], Some(5)),
        Err(Error::Invalid(_))
    ));
    assert!(matches!(
        env.app
            .tutor_start(TutorKind::Tutor, None, vec!["concepts/nope".into()], None),
        Err(Error::NotFound(_))
    ));
    assert!(matches!(
        env.app.tutor_send("nope", "hello", &[]),
        Err(Error::NotFound(_))
    ));
    assert!(matches!(
        env.app.tutor_get_session("../../x"),
        Err(Error::Invalid(_))
    ));
    assert!(matches!(
        env.app.tutor_delete_session("nope"),
        Err(Error::NotFound(_))
    ));
    env.app.set_agent_paths(Some(DetectedAgents::default()));
    assert!(matches!(
        env.app
            .tutor_start(TutorKind::Tutor, Some("Entropy".into()), vec![], None),
        Err(Error::NoAgent)
    ));
    assert!(env.app.tutor_list_sessions().is_empty());
    assert!(env.events.try_iter().next().is_none());
}

#[test]
fn topic_sessions_list_newest_first_and_empty_messages_are_refused() {
    let env = env();
    let first = env
        .app
        .tutor_start(
            TutorKind::Tutor,
            Some("  Information   theory ".into()),
            vec![
                "concepts/bit".into(),
                "concepts/entropy".into(),
                "concepts/bit".into(),
            ],
            Some(9),
        )
        .unwrap();
    assert_eq!(first.title, "Information theory");
    assert_eq!(first.topic, "Information theory");
    assert_eq!(first.note_ids, ["concepts/bit", "concepts/entropy"]);
    assert_eq!(first.target_level, 5);
    env.wait_for_turn_end();
    // The target the tutor reports wins over the one asked for.
    assert_eq!(
        env.app
            .tutor_get_session(&first.id)
            .unwrap()
            .session
            .target_level,
        4
    );

    let second = env
        .app
        .tutor_start(
            TutorKind::Tutor,
            Some("Thermodynamics".into()),
            vec![],
            None,
        )
        .unwrap();
    assert!(second.note_ids.is_empty());
    env.wait_for_turn_end();
    let args = env.turn_args(1);
    assert!(args.iter().any(|a| a.contains("none were chosen")));
    assert_eq!(
        env.app
            .tutor_list_sessions()
            .iter()
            .map(|s| s.id.as_str())
            .collect::<Vec<_>>(),
        [second.id.as_str(), first.id.as_str()]
    );

    assert!(matches!(
        env.app.tutor_send(&first.id, "  \n ", &[]),
        Err(Error::Invalid(_))
    ));
    // Two sessions may think at the same time.
    env.app.tutor_send(&first.id, "slow", &[]).unwrap();
    env.app.tutor_send(&second.id, "disorder", &[]).unwrap();
    env.wait_for("the second session's reply", |event| {
        matches!(event, Event::TutorSessionUpdated(s) if s.id == second.id && s.status == TutorStatus::Idle)
    });
    assert!(env.app.tutor_cancel(&first.id));
    env.wait_for("the first session to stop", |event| {
        matches!(event, Event::TutorSessionUpdated(s) if s.id == first.id && s.status == TutorStatus::Idle)
    });
}

#[test]
fn deleting_a_session_removes_its_mastery_and_stops_its_turn() {
    let env = env();
    let session = env.start_on_entropy();
    env.app.tutor_send(&session.id, "disorder", &[]).unwrap();
    env.wait_for_turn_end();
    assert_eq!(
        env.app.get_note("concepts/entropy").unwrap().mastery,
        Some(3)
    );

    // Delete while a reply is being written.
    env.app.tutor_send(&session.id, "slow", &[]).unwrap();
    env.wait_for("the tutor to start answering", |event| {
        matches!(event, Event::TutorDelta { .. })
    });
    env.app.tutor_delete_session(&session.id).unwrap();
    assert_eq!(env.events.try_iter().last(), Some(Event::VaultChanged));

    assert!(env.app.tutor_list_sessions().is_empty());
    assert!(matches!(
        env.app.tutor_get_session(&session.id),
        Err(Error::NotFound(_))
    ));
    assert_eq!(env.app.get_note("concepts/entropy").unwrap().mastery, None);
    assert!(env
        .app
        .get_graph()
        .unwrap()
        .nodes
        .iter()
        .all(|n| n.mastery.is_none()));

    // The stopped turn leaves nothing behind: no events, no files.
    std::thread::sleep(Duration::from_millis(2500));
    assert!(env.events.try_iter().next().is_none());
    let left: Vec<_> = fs::read_dir(env.vault_dir().join(".postgrad/tutor"))
        .unwrap()
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.file_name())
        .filter(|name| name.to_string_lossy().ends_with(".json"))
        .collect();
    assert!(left.is_empty(), "{left:?}");
}

#[test]
fn reopening_marks_an_interrupted_session_failed_and_it_resumes() {
    let env = env();
    let session = env.start_on_entropy();
    // As if the app had quit in the middle of a reply.
    let path = env
        .vault_dir()
        .join(format!(".postgrad/tutor/{}.json", session.id));
    let mut file = env.session_file(&session.id);
    file["session"]["status"] = "thinking".into();
    fs::write(&path, file.to_string()).unwrap();

    let reopened = Postgrad::open(env.dir.path().join("config")).unwrap();
    let recovered = reopened.tutor_get_session(&session.id).unwrap();
    assert_eq!(recovered.session.status, TutorStatus::Failed);
    assert!(recovered
        .session
        .error
        .as_deref()
        .unwrap()
        .contains("interrupted"));
    assert_eq!(recovered.messages.len(), 1);
    assert_eq!(recovered.session.skills.len(), 2);

    // Sending again picks the conversation up where the agent has it.
    let events = reopened.subscribe();
    reopened.set_agent_paths(Some(DetectedAgents {
        claude: Some(
            env.dir
                .path()
                .join("bin/claude")
                .to_string_lossy()
                .into_owned(),
        ),
        codex: None,
    }));
    reopened.tutor_send(&session.id, "disorder", &[]).unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let event = events
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .expect("the turn to end");
        if matches!(&event, Event::TutorSessionUpdated(s) if s.status == TutorStatus::Idle) {
            break;
        }
    }
    let n = fs::read_dir(env.vault_dir().join(".postgrad"))
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_string_lossy().starts_with("fake-turn-"))
        .count();
    assert!(env
        .turn_args(n - 1)
        .windows(2)
        .any(|w| w == ["--resume", "sess-42"]));
}

#[test]
fn a_missing_agent_fails_the_turn_and_a_first_turn_is_retried_from_scratch() {
    let env = env();
    // The CLI disappears between starting the session and running the turn.
    fs::write(env.dir.path().join("bin/claude"), "#!/bin/sh\nexit 7\n").unwrap();
    let session = env
        .app
        .tutor_start(TutorKind::Tutor, Some("Entropy".into()), vec![], None)
        .unwrap();
    let events = env.wait_for_turn_end();
    let Some(Event::TutorSessionUpdated(failed)) = events.last() else {
        panic!("{events:#?}");
    };
    assert_eq!(failed.status, TutorStatus::Failed);
    assert_eq!(
        failed.error.as_deref(),
        Some("the agent exited with status 7")
    );
    assert!(env.session_file(&session.id)["agentSessionId"].is_null());

    // With the agent back, the user's message opens the conversation: no
    // session to resume, the kickoff plus what they wrote.
    env.install(AgentKind::Claude, FAKE_CLAUDE);
    env.app
        .tutor_send(&session.id, "I know the basics", &[])
        .unwrap();
    env.wait_for_turn_end();
    let args = env.turn_args(0);
    assert!(!args.iter().any(|a| a == "--resume"));
    assert!(args.iter().any(|a| a == "Begin the session."));
    assert_eq!(args.last().unwrap(), "I know the basics");
    let transcript = env.app.tutor_get_session(&session.id).unwrap();
    assert_eq!(transcript.session.status, TutorStatus::Idle);
    assert_eq!(transcript.session.skills.len(), 2);
    assert_eq!(env.session_file(&session.id)["agentSessionId"], "sess-42");

    // A session whose CLI is no longer installed says so.
    env.app.set_agent_paths(Some(DetectedAgents::default()));
    env.app.tutor_send(&session.id, "hello", &[]).unwrap();
    let events = env.wait_for_turn_end();
    let Some(Event::TutorSessionUpdated(failed)) = events.last() else {
        panic!("{events:#?}");
    };
    assert!(failed.error.as_deref().unwrap().contains("`claude`"));
}

#[test]
fn codex_sessions_start_and_resume_a_thread() {
    let env = env();
    env.install(AgentKind::Codex, FAKE_CODEX);
    let session = env
        .app
        .tutor_start(TutorKind::Tutor, Some("Bits".into()), vec![], Some(5))
        .unwrap();
    assert_eq!(session.agent, AgentKind::Codex);
    let events = env.wait_for_turn_end();
    // Codex reports a message once, complete: one delta, block hidden.
    assert_eq!(
        deltas(&events)
            .iter()
            .map(|(_, text)| *text)
            .collect::<Vec<_>>(),
        ["What is a bit?"]
    );
    let transcript = env.app.tutor_get_session(&session.id).unwrap();
    assert_eq!(transcript.messages[0].text, "What is a bit?");
    assert_eq!(transcript.session.skills[0].level, 1);
    assert_eq!(transcript.session.target_level, 5);
    assert_eq!(transcript.session.overall, 0.2);
    assert_eq!(env.session_file(&session.id)["agentSessionId"], "thread-7");

    let args = env.turn_args(0);
    assert_eq!(
        args[..7],
        [
            "exec",
            "--json",
            "--skip-git-repo-check",
            "--sandbox",
            "read-only",
            "-C",
            env.vault_dir().to_str().unwrap()
        ]
    );
    assert_eq!(args[7], "--");
    assert!(args[8].starts_with("<!-- Adapted from Jane Street's socratic-tutor skill"));
    assert_eq!(args.last().unwrap(), "Begin the session.");

    env.app
        .tutor_send(&session.id, "A binary digit", &[])
        .unwrap();
    env.wait_for_turn_end();
    let args = env.turn_args(1);
    assert_eq!(
        args[7..],
        ["resume", "thread-7", "--", "A binary digit"],
        "{args:?}"
    );
}
