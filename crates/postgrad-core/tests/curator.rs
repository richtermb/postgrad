//! End-to-end tests of the graph chat (curator sessions) of the `Postgrad`
//! facade, with a shell script standing in for the agent CLI.
#![cfg(unix)]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use postgrad_core::{
    AgentKind, CaptureStatus, DetectedAgents, Error, Event, NewCapture, Postgrad, RunStatus,
    TutorKind, TutorRole, TutorSession, TutorStatus,
};

/// A fake `claude`. Every invocation records its arguments in
/// `.postgrad/fake-turn-<n>`. What it does depends on the last argument (the
/// user's text, or the ingest prompt):
/// - contains `merge`: folds `hugo-chavez-wikipedia` into `hugo-chavez` the
///   way the curator prompt asks (alias, cards moved, duplicate marked
///   `trash: true`), announcing its edits as tool uses
/// - contains `slow` or is an ingest prompt: starts, then hangs
/// - contains `fail`: half-does a change, then exits 1
/// - anything else: answers without touching the vault
const FAKE_CLAUDE: &str = r#"#!/bin/sh
n=$(ls .postgrad | grep -c '^fake-turn-')
printf '%s\n' "$@" > ".postgrad/fake-turn-$n"
for arg; do last=$arg; done
tool() {
  printf '{"type":"assistant","message":{"role":"assistant","content":[{"type":"tool_use","id":"t","name":"%s","input":{"file_path":"%s/%s"}}]},"parent_tool_use_id":null,"session_id":"sess-9"}\n' "$1" "$PWD" "$2"
}
message() {
  printf '{"type":"stream_event","event":{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"%s"}},"session_id":"sess-9","parent_tool_use_id":null}\n' "$1"
  printf '{"type":"assistant","message":{"role":"assistant","content":[{"type":"text","text":"%s"}]},"parent_tool_use_id":null,"session_id":"sess-9"}\n' "$1"
  printf '{"type":"result","subtype":"success","is_error":false,"result":"%s","session_id":"sess-9"}\n' "$1"
}
echo '{"type":"system","subtype":"init","session_id":"sess-9","model":"fake-model"}'
case "$last" in
  *merge*)
    tool Read concepts/hugo-chavez-wikipedia.md
    tool Edit concepts/hugo-chavez.md
    cat > concepts/hugo-chavez.md <<EOF2
---
title: Hugo Chávez
aliases: ["Hugo Chávez (Wikipedia)", Hugo Chavez]
sources:
  - title: "Hugo Chávez — Wikipedia"
    capture: c1
---

# Hugo Chávez

President of Venezuela from 1999 to 2013. Founder of [[Chavismo]].

## Flashcards

Q: Which country did Hugo Chávez lead?
A: Venezuela.

Q: In which year was Hugo Chávez born?
A: 1954.
EOF2
    tool Edit concepts/hugo-chavez-wikipedia.md
    sed -e 's/^title:.*/&\
trash: true/' concepts/hugo-chavez-wikipedia.md > x.tmp && mv x.tmp concepts/hugo-chavez-wikipedia.md
    message 'Merged [[Hugo Chávez (Wikipedia)]] into [[Hugo Chávez]] and moved the duplicate to the trash.'
    ;;
  *slow*|*"Captures to process"*)
    sleep 30
    ;;
  *fail*)
    tool Write concepts/half-done.md
    printf -- '---\ntitle: Half done\n---\n\n## Flashcards\n\nQ: Half?\nA: Done.\n' > concepts/half-done.md
    echo 'Error: boom' >&2
    exit 1
    ;;
  *)
    message 'There are three notes on Venezuela.'
    ;;
esac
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

    /// The arguments of the n-th invocation of the fake agent, one per line
    /// (arguments containing newlines span several).
    fn turn_args(&self, n: usize) -> String {
        fs::read_to_string(self.vault_dir().join(format!(".postgrad/fake-turn-{n}"))).unwrap()
    }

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

    /// Waits until a graph chat turn is completely over: the vault change is
    /// the last thing it announces.
    fn wait_for_turn_end(&self) -> Vec<Event> {
        let mut events = self.wait_for("the turn to settle", |event| {
            matches!(event, Event::TutorSessionUpdated(s) if s.status != TutorStatus::Thinking)
        });
        events.extend(self.wait_for("the vault change", |event| {
            matches!(event, Event::VaultChanged)
        }));
        events
    }

    fn chat(&self) -> TutorSession {
        self.app
            .tutor_start(TutorKind::Curator, None, vec![], None)
            .unwrap()
    }
}

/// A fresh app whose vault holds the duplicate from the owner's report: a
/// concept, a second note on the same subject named after the web page, and
/// a note linking to the latter.
fn env() -> Env {
    let dir = tempfile::tempdir().unwrap();
    let config_dir = dir.path().join("config");
    fs::create_dir_all(&config_dir).unwrap();
    fs::write(
        config_dir.join("config.json"),
        serde_json::json!({ "vaultPath": dir.path().join("vault"), "autoProcess": false })
            .to_string(),
    )
    .unwrap();
    let app = Postgrad::open(&config_dir).unwrap();
    let mut settings = app.get_settings();
    settings.auto_process = false;
    settings.agent_web_access = false;
    app.set_settings(settings).unwrap();
    let vault = dir.path().join("vault");
    fs::write(
        vault.join("concepts/hugo-chavez.md"),
        "---\ntitle: Hugo Chávez\n---\n\n# Hugo Chávez\n\nPresident of Venezuela.\n\n## Flashcards\n\nQ: Which country did Hugo Chávez lead?\nA: Venezuela.\n",
    )
    .unwrap();
    fs::write(
        vault.join("concepts/hugo-chavez-wikipedia.md"),
        "---\ntitle: Hugo Chávez (Wikipedia)\n---\n\n# Hugo Chávez (Wikipedia)\n\nBorn in 1954. Founder of [[Chavismo]].\n\n## Flashcards\n\nQ: In which year was Hugo Chávez born?\nA: 1954.\n",
    )
    .unwrap();
    fs::write(
        vault.join("concepts/chavismo.md"),
        "---\ntitle: Chavismo\n---\n\n# Chavismo\n\nThe ideology of [[Hugo Chávez (Wikipedia)]].\n",
    )
    .unwrap();
    let path = dir.path().join("bin/claude");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, FAKE_CLAUDE).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    app.set_agent_paths(Some(DetectedAgents {
        claude: Some(path.to_string_lossy().into_owned()),
        codex: None,
    }));
    let events = app.subscribe();
    Env { dir, app, events }
}

#[test]
fn a_graph_chat_starts_idle_and_runs_nothing() {
    let env = env();
    let session = env.chat();
    assert_eq!(session.kind, TutorKind::Curator);
    assert_eq!(session.title, "Graph chat");
    assert_eq!(session.topic, "");
    assert!(session.note_ids.is_empty());
    assert_eq!(session.status, TutorStatus::Idle);
    assert_eq!(session.agent, AgentKind::Claude);
    assert_eq!(serde_json::to_value(&session).unwrap()["kind"], "curator");
    assert_eq!(
        env.events.try_iter().collect::<Vec<_>>(),
        [Event::TutorSessionUpdated(session.clone())]
    );

    // No agent process was started and the vault is free.
    std::thread::sleep(Duration::from_millis(200));
    assert!(!env.vault_dir().join(".postgrad/fake-turn-0").exists());
    assert_eq!(env.app.active_run_id(), None);
    let transcript = env.app.tutor_get_session(&session.id).unwrap();
    assert!(transcript.messages.is_empty());
    assert_eq!(env.app.tutor_list_sessions(), [session]);

    // Notes may be given; unknown ones are refused as for a tutor session.
    let on_notes = env
        .app
        .tutor_start(
            TutorKind::Curator,
            Some("  Venezuela  ".into()),
            vec!["Concepts/Chavismo.md".into()],
            None,
        )
        .unwrap();
    assert_eq!(on_notes.topic, "Venezuela");
    assert_eq!(on_notes.note_ids, ["concepts/chavismo"]);
    assert_eq!(on_notes.title, "Graph chat");
    assert!(matches!(
        env.app
            .tutor_start(TutorKind::Curator, None, vec!["concepts/nope".into()], None),
        Err(Error::NotFound(_))
    ));
    // A tutoring session still needs a topic or a note.
    assert!(matches!(
        env.app.tutor_start(TutorKind::Tutor, None, vec![], None),
        Err(Error::Invalid(_))
    ));
}

#[test]
fn a_merge_changes_the_vault_trashes_the_duplicate_and_syncs_the_cards() {
    let env = env();
    // The cards as they are before the chat: one per note.
    let before = env.app.list_due_cards(10).unwrap();
    assert_eq!(before.len(), 2);
    assert_eq!(env.app.get_graph().unwrap().nodes.len(), 3);
    let led = before
        .iter()
        .find(|card| card.question.starts_with("Which country"))
        .unwrap();
    env.app.grade_card(&led.id, 4).unwrap();

    let session = env.chat();
    env.events.try_iter().count();
    let text = "merge the Wikipedia one into this note\nand keep the cards";
    let sent = env
        .app
        .tutor_send(
            &session.id,
            text,
            &[
                "concepts/hugo-chavez".into(),
                "[[Chavismo]]".into(),
                "concepts/hugo-chavez.md".into(),
                "concepts/nope".into(),
            ],
        )
        .unwrap();
    // The stored message is what the user typed, without the context line.
    assert_eq!(sent.text, text);
    assert_eq!(sent.role, TutorRole::User);
    // The turn holds the vault.
    assert!(env
        .app
        .active_run_id()
        .is_some_and(|id| id.starts_with("chat-")));
    let events = env.wait_for_turn_end();

    // Events: the user's message, thinking under the new title, the file
    // activity, the reply streaming, the reply, idle, the vault change.
    assert_eq!(
        events[0],
        Event::TutorMessageAdded {
            session_id: session.id.clone(),
            message: sent.clone()
        }
    );
    let Event::TutorSessionUpdated(thinking) = &events[1] else {
        panic!("{:?}", events[1]);
    };
    assert_eq!(thinking.status, TutorStatus::Thinking);
    assert_eq!(thinking.title, "merge the Wikipedia one into this note");
    let activity: Vec<&str> = events
        .iter()
        .filter_map(|event| match event {
            Event::TutorActivity { session_id, line } if *session_id == session.id => {
                Some(line.as_str())
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        activity,
        [
            "Reading concepts/hugo-chavez-wikipedia.md",
            "Editing concepts/hugo-chavez.md",
            "Editing concepts/hugo-chavez-wikipedia.md"
        ]
    );
    let reply = "Merged [[Hugo Chávez (Wikipedia)]] into [[Hugo Chávez]] and moved the duplicate to the trash.";
    assert!(events
        .iter()
        .any(|event| matches!(event, Event::TutorDelta { text, .. } if text == reply)));
    let added: Vec<_> = events
        .iter()
        .filter_map(|event| match event {
            Event::TutorMessageAdded { message, .. } if message.role == TutorRole::Tutor => {
                Some(message.text.as_str())
            }
            _ => None,
        })
        .collect();
    assert_eq!(added, [reply]);
    assert_eq!(events.last(), Some(&Event::VaultChanged));
    assert_eq!(
        events
            .iter()
            .filter(|event| matches!(event, Event::VaultChanged))
            .count(),
        1
    );
    // The reply is announced only once the vault is tidy and free again.
    assert_eq!(env.app.active_run_id(), None);

    // The session: idle, titled by the first message, no skill map.
    let transcript = env.app.tutor_get_session(&session.id).unwrap();
    assert_eq!(transcript.session.status, TutorStatus::Idle);
    assert_eq!(transcript.session.error, None);
    assert_eq!(transcript.session.kind, TutorKind::Curator);
    assert_eq!(
        transcript.session.title,
        "merge the Wikipedia one into this note"
    );
    assert!(transcript.session.skills.is_empty());
    assert_eq!(transcript.messages.len(), 2);
    assert_eq!(transcript.messages[0].text, text);
    assert_eq!(transcript.messages[1].text, reply);

    // The agent ran with write access to the vault, no shell and (web access
    // being off) no web tools, and was told which notes are open.
    let args = env.turn_args(0);
    assert!(args.starts_with(
        "-p\n--output-format\nstream-json\n--verbose\n--include-partial-messages\n--append-system-prompt\nYou are the librarian of a personal learning vault"
    ));
    assert!(args.contains(
        "\n--permission-mode\nacceptEdits\n--tools\nRead,Write,Edit,Glob,Grep\n--allowedTools\nRead\nWrite\nEdit\nGlob\nGrep\n--\n"
    ));
    assert!(!args.contains("--resume") && !args.contains("Bash") && !args.contains("WebFetch"));
    assert!(args.contains("You have no web access in this chat"));
    assert!(args.ends_with(&format!(
        "\n--\nThe user currently has these notes open: `concepts/hugo-chavez.md` (Hugo Chávez), `concepts/chavismo.md` (Chavismo).\n\n{text}\n"
    )));

    // The vault: the duplicate is in the trash (without its mark), out of
    // the graph, and every link still resolves.
    let vault = env.vault_dir();
    assert!(!vault.join("concepts/hugo-chavez-wikipedia.md").exists());
    let trashed =
        fs::read_to_string(vault.join(".trash/concepts/hugo-chavez-wikipedia.md")).unwrap();
    assert!(trashed.contains("Born in 1954.") && !trashed.contains("trash:"));
    let graph = env.app.get_graph().unwrap();
    let ids: Vec<&str> = graph.nodes.iter().map(|n| n.id.as_str()).collect();
    // The notes the agent left under other file names are now named after
    // their titles, as Obsidian needs them.
    assert_eq!(ids, ["concepts/Chavismo", "concepts/Hugo Chávez"]);
    assert!(vault.join("concepts/Hugo Chávez.md").is_file());
    assert!(!vault.join("concepts/hugo-chavez.md").exists());
    assert_eq!(
        graph
            .nodes
            .iter()
            .filter(|n| n.title.contains("Hugo Chávez"))
            .count(),
        1
    );
    assert_eq!(graph.edges.len(), 1);
    assert!(env.app.broken_links().unwrap().is_empty());
    // The id from before the rename still finds the note.
    let note = env.app.get_note("concepts/hugo-chavez").unwrap();
    assert_eq!(note.id, "concepts/Hugo Chávez");
    assert_eq!(note.backlinks[0].id, "concepts/Chavismo");
    assert_eq!(note.sources[0].title, "Hugo Chávez — Wikipedia");
    assert_eq!(note.sources[0].capture.as_deref(), Some("c1"));
    assert!(matches!(
        env.app.get_note("concepts/hugo-chavez-wikipedia"),
        Err(Error::NotFound(_))
    ));

    // The cards followed the notes: both belong to the kept note, the one
    // already reviewed kept its schedule, the removed note's card is gone.
    assert_eq!(note.cards.len(), 2);
    assert_eq!(note.cards[0].reps, 1);
    assert_eq!(note.cards[1].reps, 0);
    assert_eq!(env.app.get_review_stats().unwrap().total_cards, 2);
    let due = env.app.list_due_cards(10).unwrap();
    assert_eq!(due.len(), 1);
    assert_eq!(due[0].note_id, "concepts/Hugo Chávez");
    assert_eq!(due[0].question, "In which year was Hugo Chávez born?");

    // The next message resumes the agent's conversation; the title stays.
    env.app
        .tutor_send(&session.id, "what is there on Venezuela?", &[])
        .unwrap();
    let events = env.wait_for_turn_end();
    assert!(!events
        .iter()
        .any(|event| matches!(event, Event::TutorActivity { .. })));
    let args = env.turn_args(1);
    assert!(args.ends_with("\n--resume\nsess-9\n--\nwhat is there on Venezuela?\n"));
    assert!(args.contains("--append-system-prompt\nYou are the librarian"));
    assert!(args.contains("\n--permission-mode\nacceptEdits\n"));
    let transcript = env.app.tutor_get_session(&session.id).unwrap();
    assert_eq!(transcript.messages.len(), 4);
    assert_eq!(
        transcript.messages[3].text,
        "There are three notes on Venezuela."
    );
    assert_eq!(
        transcript.session.title,
        "merge the Wikipedia one into this note"
    );
}

#[test]
fn web_tools_follow_the_web_access_setting() {
    let env = env();
    let mut settings = env.app.get_settings();
    settings.agent_web_access = true;
    env.app.set_settings(settings).unwrap();
    let session = env.chat();
    env.app.tutor_send(&session.id, "hello", &[]).unwrap();
    env.wait_for_turn_end();
    let args = env.turn_args(0);
    assert!(args.contains(
        "\n--tools\nRead,Write,Edit,Glob,Grep,WebFetch,WebSearch\n--allowedTools\nRead\nWrite\nEdit\nGlob\nGrep\nWebFetch\nWebSearch\n--\nhello\n"
    ));
    assert!(args.contains("You may use the web"));
    assert!(!args.contains("Bash"));
}

#[test]
fn only_one_writer_of_the_vault_at_a_time() {
    let env = env();
    let first = env.chat();
    let second = env.chat();
    let tutor = env
        .app
        .tutor_start(TutorKind::Tutor, Some("Venezuela".into()), vec![], None)
        .unwrap();
    env.wait_for("the tutor's first turn", |event| {
        matches!(event, Event::TutorSessionUpdated(s) if s.id == tutor.id && s.status != TutorStatus::Thinking)
    });
    env.app
        .add_capture(NewCapture {
            app: "Safari".into(),
            title: "Chavismo".into(),
            ..Default::default()
        })
        .unwrap();

    // A graph chat turn is running...
    env.app.tutor_send(&first.id, "slow", &[]).unwrap();
    env.wait_for("the turn to start", |event| {
        matches!(event, Event::TutorSessionUpdated(s) if s.id == first.id && s.status == TutorStatus::Thinking)
    });
    // ...so nothing else may write the vault: not the same chat, not another
    // chat, not an ingest or a reorganize run.
    assert!(matches!(
        env.app.tutor_send(&first.id, "again", &[]),
        Err(Error::TutorBusy)
    ));
    let refused = env.app.tutor_send(&second.id, "merge", &[]).unwrap_err();
    assert!(matches!(refused, Error::CuratorBusy), "{refused}");
    assert_eq!(
        refused.to_string(),
        "the graph chat is changing the vault: wait for its reply to finish"
    );
    assert!(matches!(env.app.process_inbox(), Err(Error::CuratorBusy)));
    assert!(matches!(env.app.reorganize(), Err(Error::CuratorBusy)));
    // The refused message was not stored and the refused chat is untouched.
    let untouched = env.app.tutor_get_session(&second.id).unwrap();
    assert!(untouched.messages.is_empty());
    assert_eq!(untouched.session.status, TutorStatus::Idle);
    assert_eq!(untouched.session.title, "Graph chat");
    // A tutoring session reads only, so it carries on regardless.
    env.app.tutor_send(&tutor.id, "tell me more", &[]).unwrap();
    env.wait_for("the tutor's reply", |event| {
        matches!(event, Event::TutorSessionUpdated(s) if s.id == tutor.id && s.status == TutorStatus::Idle)
    });

    // Cancelling the turn frees the vault.
    assert!(env.app.tutor_cancel(&first.id));
    env.wait_for("the cancelled turn to settle", |event| {
        matches!(event, Event::TutorSessionUpdated(s) if s.id == first.id && s.status == TutorStatus::Idle)
    });
    env.wait_for("the vault change", |event| {
        matches!(event, Event::VaultChanged)
    });
    assert_eq!(env.app.active_run_id(), None);

    // The other way round: while an ingest run is in progress, a graph chat
    // turn is refused, and a tutoring turn is not.
    let run = env.app.process_inbox().unwrap();
    assert_eq!(run.status, RunStatus::Running);
    let refused = env.app.tutor_send(&second.id, "merge", &[]).unwrap_err();
    assert!(matches!(refused, Error::AgentBusy), "{refused}");
    assert!(env
        .app
        .tutor_get_session(&second.id)
        .unwrap()
        .messages
        .is_empty());
    env.app.tutor_send(&tutor.id, "and more", &[]).unwrap();
    assert!(env.app.cancel_agent_run());
    env.wait_for(
        "the run to end",
        |event| matches!(event, Event::AgentRunUpdated(r) if r.status == RunStatus::Cancelled),
    );
    assert_eq!(
        env.app.list_captures().unwrap()[0].status,
        CaptureStatus::Pending
    );

    // And once the run is over the chat works.
    env.app.tutor_send(&second.id, "hello", &[]).unwrap();
    env.wait_for("the chat's reply", |event| {
        matches!(event, Event::TutorSessionUpdated(s) if s.id == second.id && s.status == TutorStatus::Idle)
    });
    assert_eq!(
        env.app
            .tutor_get_session(&second.id)
            .unwrap()
            .messages
            .len(),
        2
    );
}

#[test]
fn a_failed_turn_still_syncs_what_it_changed_and_frees_the_vault() {
    let env = env();
    let session = env.chat();
    env.events.try_iter().count();
    env.app.tutor_send(&session.id, "fail", &[]).unwrap();
    let events = env.wait_for_turn_end();
    assert_eq!(events.last(), Some(&Event::VaultChanged));
    assert!(events.iter().any(|event| matches!(
        event,
        Event::TutorActivity { line, .. } if line == "Writing concepts/half-done.md"
    )));
    let transcript = env.app.tutor_get_session(&session.id).unwrap();
    assert_eq!(transcript.session.status, TutorStatus::Failed);
    assert!(transcript.session.error.unwrap().contains("boom"));
    assert_eq!(transcript.messages.len(), 1);
    assert_eq!(env.app.active_run_id(), None);
    // What the agent wrote before failing is in the graph and the reviews.
    assert_eq!(env.app.get_review_stats().unwrap().total_cards, 3);
    assert!(env.app.get_note("concepts/half-done").is_ok());

    // The agent reported its conversation before failing, so the next
    // message resumes it.
    env.app.tutor_send(&session.id, "hello", &[]).unwrap();
    env.wait_for_turn_end();
    assert!(env.turn_args(1).contains("\n--resume\nsess-9\n"));
    assert_eq!(
        env.app
            .tutor_get_session(&session.id)
            .unwrap()
            .session
            .status,
        TutorStatus::Idle
    );
}

#[test]
fn a_capture_that_arrives_during_a_chat_turn_is_processed_afterwards() {
    let env = env();
    let mut settings = env.app.get_settings();
    settings.auto_process = true;
    env.app.set_settings(settings).unwrap();
    let session = env.chat();
    env.app.tutor_send(&session.id, "slow", &[]).unwrap();
    // The vault is taken: the capture is stored and stays pending.
    let capture = env
        .app
        .add_capture(NewCapture {
            app: "Safari".into(),
            title: "Chavismo".into(),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(capture.status, CaptureStatus::Pending);
    assert!(env.app.list_agent_runs().is_empty());

    env.app.tutor_cancel(&session.id);
    // Once the turn is over the inbox run starts by itself.
    env.wait_for(
        "the ingest run to start",
        |event| matches!(event, Event::AgentRunUpdated(r) if r.status == RunStatus::Running),
    );
    env.app.cancel_agent_run();
    env.wait_for(
        "the run to end",
        |event| matches!(event, Event::AgentRunUpdated(r) if r.status != RunStatus::Running),
    );
}
