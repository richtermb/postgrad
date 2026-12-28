//! End-to-end tests of the `Postgrad` facade, with a shell script standing in
//! for the agent CLI.
#![cfg(unix)]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use postgrad_core::{
    AgentKind, AgentPreference, CaptureStatus, CardState, DetectedAgents, Error, Event, NewCapture,
    NoteKind, NoteSource, Postgrad, RunKind, RunStatus, Settings, INGEST_BATCH_SIZE,
};

/// A fake `claude`: handles every capture that is `processing`.
/// - title "Slack": marks it failed with an error (not learning material)
///   and titles it
/// - title "Ignore me": leaves it untouched
/// - anything else: writes two concept notes (the first with the capture as
///   its source), then marks the capture processed, titles it and lists the
///   notes it wrote (in three spellings, plus one that does not exist)
const FAKE_AGENT: &str = r#"#!/bin/sh
printf '%s\n' "$@" > .postgrad/last-args.txt
echo '{"type":"system","subtype":"init","model":"fake-model"}'
for f in inbox/*.md; do
  grep -q '^status: processing' "$f" || continue
  id=$(basename "$f" .md)
  if grep -q '^title: "\{0,1\}Slack' "$f"; then
    sed -e 's/^status: processing/status: failed/' -e 's/^error:.*/error: not learning material: a chat window/' -e 's/^title:.*/title: "Slack — a chat window"/' "$f" > "$f.tmp" && mv "$f.tmp" "$f"
  elif grep -q '^title: Ignore me' "$f"; then
    :
  else
    echo "{\"type\":\"assistant\",\"message\":{\"content\":[{\"type\":\"tool_use\",\"name\":\"Write\",\"input\":{\"file_path\":\"$PWD/concepts/entropy-$id.md\"}}]}}"
    cat > "concepts/entropy-$id.md" <<EOF2
---
title: Entropy $id
tags: [physics]
sources:
  - title: "Entropy — Example"
    url: https://example.org/Entropy
    capture: $id
---

# Entropy $id

A measure of disorder. Named by [[Rudolf Clausius $id]]. See also [[Nonexistent]].

## Flashcards

Q: What does entropy $id measure?
A: Disorder.

Q: Who introduced entropy $id?
A: Clausius.
EOF2
    cat > "concepts/rudolf-clausius-$id.md" <<EOF2
---
title: Rudolf Clausius $id
---

# Rudolf Clausius $id

A physicist. Coined the name of [[Entropy $id]].
EOF2
    awk -v id="$id" '
      /^status: processing/ { print "status: processed"; next }
      /^title:/ { print "title: \"Entropy — Example\""; next }
      /^error:/ {
        print
        print "notes:"
        print "  - concepts/entropy-" id
        print "  - \"[[Rudolf Clausius " id "]]\""
        print "  - Concepts/Entropy-" id ".md"
        print "  - concepts/nope"
        next
      }
      { print }' "$f" > "$f.tmp" && mv "$f.tmp" "$f"
  fi
done
echo '{"type":"result","subtype":"success","is_error":false,"result":"Added notes and cards."}'
"#;

const FAILING_AGENT: &str = "#!/bin/sh\necho 'Error: not logged in' >&2\nexit 1\n";
const SLOW_AGENT: &str = "#!/bin/sh\necho '{\"type\":\"system\",\"subtype\":\"init\"}'\nsleep 30\n";
const REORG_AGENT: &str = r#"#!/bin/sh
printf '%s\n' "$@" > .postgrad/last-args.txt
echo '# Tidy' > concepts/tidy.md
echo '{"type":"result","subtype":"success","is_error":false,"result":"Merged nothing."}'
"#;

struct Env {
    dir: tempfile::TempDir,
    app: Postgrad,
    events: Receiver<Event>,
}

impl Env {
    fn config_dir(&self) -> PathBuf {
        self.dir.path().join("config")
    }

    fn vault_dir(&self) -> PathBuf {
        self.dir.path().join("vault")
    }

    fn install_agent(&self, name: &str, script: &str) {
        let path = self.dir.path().join("bin").join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, script).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        self.app.set_agent_paths(Some(DetectedAgents {
            claude: Some(path.to_string_lossy().into_owned()),
            codex: None,
        }));
    }

    fn set(&self, change: impl FnOnce(&mut Settings)) {
        let mut settings = self.app.get_settings();
        change(&mut settings);
        self.app.set_settings(settings).unwrap();
    }

    fn drain(&self) -> Vec<Event> {
        self.events.try_iter().collect()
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

    fn wait_for_run_end(&self) -> Vec<Event> {
        self.wait_for("the agent run to end", |event| {
            matches!(event, Event::AgentRunUpdated(run) if run.status != RunStatus::Running)
        })
    }
}

/// A fresh app with its own config dir and vault, no agent installed and
/// auto-processing off, so a test never launches a real agent CLI.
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
    app.set_agent_paths(Some(DetectedAgents::default()));
    let mut settings = app.get_settings();
    settings.auto_process = false;
    app.set_settings(settings).unwrap();
    let events = app.subscribe();
    Env { dir, app, events }
}

fn page(title: &str) -> NewCapture {
    NewCapture {
        app: "Safari".into(),
        title: title.into(),
        url: Some(format!("https://example.org/{}", title.replace(' ', "_"))),
        text: Some("Some page text".into()),
        screenshot_bytes: Some(b"\xff\xd8\xff fake".to_vec()),
        ..Default::default()
    }
}

#[test]
fn facade_is_send_sync_and_clone() {
    fn assert_traits<T: Send + Sync + Clone + 'static>() {}
    assert_traits::<Postgrad>();
}

#[test]
fn open_initializes_vault_and_persists_settings() {
    let env = env();
    let vault = env.vault_dir();
    for path in [
        "inbox",
        "concepts",
        ".postgrad/runs",
        "CLAUDE.md",
        "AGENTS.md",
        ".postgrad/settings.json",
        ".postgrad/reviews.sqlite",
    ] {
        assert!(vault.join(path).exists(), "{path}");
    }
    let settings = env.app.get_settings();
    assert_eq!(settings.vault_path, vault.to_string_lossy());
    assert_eq!(settings.agent, AgentPreference::Auto);
    assert!(!settings.auto_process);

    let status = env.app.get_status();
    assert_eq!(status.vault_path, settings.vault_path);
    assert_eq!(status.agents, DetectedAgents::default());
    assert_eq!(status.active_agent, None);
    assert!(!status.listening);

    env.install_agent("claude", FAKE_AGENT);
    let status = env.app.get_status();
    assert_eq!(status.active_agent, Some(AgentKind::Claude));
    assert!(status.agents.claude.unwrap().ends_with("bin/claude"));
    // An explicit preference for a missing agent is not silently replaced.
    env.set(|s| s.agent = AgentPreference::Codex);
    assert_eq!(env.app.get_status().active_agent, None);

    // Settings survive a restart.
    env.set(|s| {
        s.new_cards_per_day = 3;
        s.shake_seconds = 1.5;
    });
    let reopened = Postgrad::open(env.config_dir()).unwrap();
    let settings = reopened.get_settings();
    assert_eq!(settings.new_cards_per_day, 3);
    assert_eq!(settings.agent, AgentPreference::Codex);
    assert_eq!(reopened.shake_detector().config().duration_ms, 1500);
}

#[test]
fn capture_lifecycle_and_events() {
    let env = env();
    env.drain();
    let first = env.app.add_capture(page("Entropy")).unwrap();
    let again = env.app.add_capture(page("Entropy")).unwrap();
    assert_eq!(
        again.id, first.id,
        "same page within a minute is de-duplicated"
    );
    let second = env.app.add_capture(page("Bayes theorem")).unwrap();

    let events = env.drain();
    assert_eq!(
        events,
        [
            Event::CaptureCreated(first.clone()),
            Event::CaptureCreated(second.clone())
        ]
    );
    let listed = env.app.list_captures().unwrap();
    assert_eq!(
        listed.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(),
        [second.id.as_str(), first.id.as_str()]
    );
    assert!(Path::new(first.screenshot_path.as_ref().unwrap()).is_file());

    env.app.delete_capture(&first.id).unwrap();
    assert_eq!(
        env.drain(),
        [Event::CaptureDeleted {
            id: first.id.clone()
        }]
    );
    assert!(!Path::new(first.screenshot_path.as_ref().unwrap()).exists());
    assert_eq!(env.app.list_captures().unwrap().len(), 1);
    assert!(matches!(
        env.app.delete_capture(&first.id),
        Err(Error::NotFound(_))
    ));
    assert!(matches!(
        env.app.retry_capture("missing"),
        Err(Error::NotFound(_))
    ));
}

#[test]
fn process_inbox_requires_an_agent_and_pending_captures() {
    let env = env();
    env.app.add_capture(page("Entropy")).unwrap();
    assert!(matches!(env.app.process_inbox(), Err(Error::NoAgent)));
    assert!(matches!(env.app.reorganize(), Err(Error::NoAgent)));
    assert_eq!(
        env.app.list_captures().unwrap()[0].status,
        CaptureStatus::Pending
    );
    assert!(env.app.list_agent_runs().is_empty());
    assert!(!env.app.cancel_agent_run());

    let empty = self::env();
    empty.install_agent("claude", FAKE_AGENT);
    assert!(matches!(
        empty.app.process_inbox_blocking(),
        Err(Error::NothingToProcess)
    ));
    assert_eq!(empty.app.active_run_id(), None);
}

#[test]
fn ingest_run_end_to_end() {
    let env = env();
    env.install_agent("claude", FAKE_AGENT);
    let good = env.app.add_capture(page("Entropy")).unwrap();
    let chat = env.app.add_capture(page("Slack")).unwrap();
    let ignored = env.app.add_capture(page("Ignore me")).unwrap();
    env.drain();

    let run = env.app.process_inbox_blocking().unwrap();
    assert_eq!(run.status, RunStatus::Succeeded, "{run:?}");
    assert_eq!(run.kind, RunKind::Ingest);
    assert_eq!(run.agent, AgentKind::Claude);
    // Oldest capture first.
    assert_eq!(
        run.capture_ids,
        [good.id.clone(), chat.id.clone(), ignored.id.clone()]
    );
    assert_eq!(run.summary.as_deref(), Some("Added notes and cards."));
    assert_eq!(run.error, None);
    assert!(run.finished_at.is_some());
    assert_eq!(env.app.active_run_id(), None);

    // Capture states: processed by the agent, failed by the agent, and
    // failed by us because the agent never settled it.
    let by_id = |id: &str| {
        env.app
            .list_captures()
            .unwrap()
            .into_iter()
            .find(|c| c.id == id)
            .unwrap()
    };
    assert_eq!(by_id(&good.id).status, CaptureStatus::Processed);
    assert_eq!(by_id(&good.id).error, None);
    assert_eq!(by_id(&chat.id).status, CaptureStatus::Failed);
    assert_eq!(
        by_id(&chat.id).error.as_deref(),
        Some("not learning material: a chat window")
    );
    assert_eq!(by_id(&ignored.id).status, CaptureStatus::Failed);
    assert!(by_id(&ignored.id)
        .error
        .unwrap()
        .contains("without processing"));
    // The agent titled the captures and said which notes it wrote; those
    // are reported as canonical ids of notes that exist.
    assert_eq!(good.title, "Entropy");
    assert_eq!(by_id(&good.id).title, "Entropy — Example");
    // The fake agent named its files some other way than by their titles:
    // they were renamed, and the list follows.
    assert_eq!(
        by_id(&good.id).notes,
        [
            format!("concepts/Entropy {}", good.id),
            format!("concepts/Rudolf Clausius {}", good.id)
        ]
    );
    let inbox = fs::read_to_string(env.vault_dir().join(format!("inbox/{}.md", good.id))).unwrap();
    assert!(
        inbox.contains(&format!(
            "notes: [\"concepts/Entropy {0}\",\"concepts/Rudolf Clausius {0}\",\"concepts/nope\"]",
            good.id
        )),
        "{inbox}"
    );
    assert!(env
        .vault_dir()
        .join(format!("concepts/Entropy {}.md", good.id))
        .is_file());
    assert!(!env
        .vault_dir()
        .join(format!("concepts/entropy-{}.md", good.id))
        .exists());
    assert_eq!(by_id(&chat.id).title, "Slack — a chat window");
    assert!(by_id(&chat.id).notes.is_empty());
    assert_eq!(by_id(&ignored.id).title, "Ignore me");
    // The capture's own data survived the agent's edit.
    assert_eq!(by_id(&good.id).chars, good.chars);
    assert_eq!(by_id(&good.id).url, good.url);
    assert_eq!(by_id(&good.id).screenshot_path, good.screenshot_path);

    // The agent was invoked as specified, in the vault, with our prompt.
    let args = fs::read_to_string(env.vault_dir().join(".postgrad/last-args.txt")).unwrap();
    assert!(args.starts_with("-p\nYou are the librarian"), "{args}");
    assert!(args.contains(&format!("- inbox file: `inbox/{}.md`", good.id)));
    assert!(args.contains(&format!("- screenshot: `inbox/{}.jpg`", good.id)));
    assert!(args.contains("\n--output-format\nstream-json\n--verbose\n--permission-mode\nacceptEdits\n--tools\nRead,Write,Edit,Glob,Grep,WebFetch,WebSearch\n--allowedTools\nRead\nWrite\nEdit\nGlob\nGrep\nWebFetch\nWebSearch\n"));

    // Events: captures went processing, then settled; the run started and
    // ended; progress lines were readable; the vault changed.
    let events = env.drain();
    let statuses_of = |id: &str| -> Vec<CaptureStatus> {
        events
            .iter()
            .filter_map(|e| match e {
                Event::CaptureUpdated(c) if c.id == id => Some(c.status),
                _ => None,
            })
            .collect()
    };
    assert_eq!(
        statuses_of(&good.id),
        [CaptureStatus::Processing, CaptureStatus::Processed]
    );
    assert_eq!(
        statuses_of(&chat.id),
        [CaptureStatus::Processing, CaptureStatus::Failed]
    );
    assert_eq!(
        statuses_of(&ignored.id),
        [CaptureStatus::Processing, CaptureStatus::Failed]
    );
    // The event that settles a capture carries what the agent recorded.
    let settled = events
        .iter()
        .rev()
        .find_map(|e| match e {
            Event::CaptureUpdated(c) if c.id == good.id => Some(c.clone()),
            _ => None,
        })
        .unwrap();
    assert_eq!(settled, by_id(&good.id));
    assert_eq!(settled.title, "Entropy — Example");
    assert_eq!(settled.notes.len(), 2);
    let run_statuses: Vec<RunStatus> = events
        .iter()
        .filter_map(|e| match e {
            Event::AgentRunUpdated(r) => Some(r.status),
            _ => None,
        })
        .collect();
    assert_eq!(run_statuses, [RunStatus::Running, RunStatus::Succeeded]);
    let log_lines: Vec<&str> = events
        .iter()
        .filter_map(|e| match e {
            Event::AgentLog { run_id, line } if *run_id == run.id => Some(line.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(
        log_lines,
        [
            "Claude Code started (fake-model)",
            &format!("Writing concepts/entropy-{}.md", good.id),
            "Finished"
        ]
    );
    assert_eq!(events.last(), Some(&Event::VaultChanged));

    // Run history and raw log.
    assert_eq!(env.app.list_agent_runs(), std::slice::from_ref(&run));
    let log = env.app.get_agent_log(&run.id).unwrap();
    assert!(log.contains("\"result\":\"Added notes and cards.\""));
    assert!(matches!(
        env.app.get_agent_log("nope"),
        Err(Error::NotFound(_))
    ));

    // Notes, graph, cards.
    let graph = env.app.get_graph().unwrap();
    assert_eq!(graph.nodes.len(), 2);
    assert_eq!(graph.edges.len(), 1);
    let concept = graph
        .nodes
        .iter()
        .find(|n| n.kind == NoteKind::Concept)
        .unwrap();
    assert_eq!(concept.id, format!("concepts/Entropy {}", good.id));
    assert_eq!(concept.title, format!("Entropy {}", good.id));
    assert_eq!(
        (concept.card_count, concept.due_cards, concept.degree),
        (2, 2, 1)
    );
    assert_eq!(concept.tags, ["physics"]);

    let note = env.app.get_note(&concept.id).unwrap();
    assert_eq!(note.cards.len(), 2);
    assert_eq!(note.cards[0].state, CardState::New);
    assert_eq!(note.cards[0].note_title, concept.title);
    assert_eq!(note.links.len(), 1);
    assert_eq!(note.backlinks.len(), 1);
    assert_eq!(
        note.links[0].id,
        format!("concepts/Rudolf Clausius {}", good.id)
    );
    // The id the file had when the agent wrote it still finds the note.
    assert_eq!(
        env.app
            .get_note(&format!("concepts/entropy-{}", good.id))
            .unwrap()
            .id,
        concept.id
    );
    assert_eq!(note.frontmatter["title"], concept.title);
    // Provenance is on the concept note; there is no source note.
    assert_eq!(
        note.sources,
        [NoteSource {
            title: "Entropy — Example".into(),
            url: Some("https://example.org/Entropy".into()),
            capture: Some(good.id.clone()),
        }]
    );
    assert!(graph.nodes.iter().all(|n| n.kind == NoteKind::Concept));
    assert!(!env.vault_dir().join("sources").exists());
    assert_eq!(env.app.broken_links().unwrap().len(), 1);
    assert_eq!(env.app.broken_links().unwrap()[0].target, "Nonexistent");

    let hits = env.app.search_notes("disorder").unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].id, concept.id);
    assert!(hits[0].snippet.contains("disorder"));

    // Reviews.
    let stats = env.app.get_review_stats().unwrap();
    assert_eq!(
        (
            stats.due_now,
            stats.new_available,
            stats.total_cards,
            stats.reviewed_today,
            stats.streak_days
        ),
        (0, 2, 2, 0, 0)
    );
    let due = env.app.list_due_cards(10).unwrap();
    assert_eq!(due.len(), 2);
    assert_eq!(
        due[0].question,
        format!("What does entropy {} measure?", good.id)
    );
    let graded = env.app.grade_card(&due[0].id, 4).unwrap();
    assert_eq!(graded.state, CardState::Review);
    assert_eq!(graded.reps, 1);
    assert!(graded.interval_days >= 1.0);
    assert!(matches!(
        env.app.grade_card(&due[0].id, 9),
        Err(Error::Invalid(_))
    ));
    assert!(matches!(
        env.app.grade_card("missing", 3),
        Err(Error::NotFound(_))
    ));
    let stats = env.app.get_review_stats().unwrap();
    assert_eq!(
        (
            stats.due_now,
            stats.new_available,
            stats.reviewed_today,
            stats.streak_days
        ),
        (0, 1, 1, 1)
    );
    assert_eq!(env.app.list_due_cards(10).unwrap().len(), 1);
    assert_eq!(
        env.app
            .get_graph()
            .unwrap()
            .nodes
            .iter()
            .find(|n| n.id == concept.id)
            .unwrap()
            .due_cards,
        1
    );

    // Editing the note by hand (as in Obsidian) is picked up on the next read.
    let path = PathBuf::from(&note.path);
    let edited = fs::read_to_string(&path)
        .unwrap()
        .replace("Q: Who introduced", "Q: Which physicist introduced");
    fs::write(&path, edited).unwrap();
    let cards = env.app.get_note(&concept.id).unwrap().cards;
    assert_eq!(cards.len(), 2);
    assert_eq!(
        cards[0].state,
        CardState::Review,
        "untouched card keeps its schedule"
    );
    assert!(cards[1].question.starts_with("Which physicist"));
    assert_eq!(cards[1].state, CardState::New);

    // Nothing left to process; a retry puts the capture back in the queue.
    assert!(matches!(
        env.app.process_inbox_blocking(),
        Err(Error::NothingToProcess)
    ));
    let retried = env.app.retry_capture(&chat.id).unwrap();
    assert_eq!(
        (retried.status, retried.error),
        (CaptureStatus::Pending, None)
    );
    let second = env.app.process_inbox_blocking().unwrap();
    assert_eq!(second.capture_ids, std::slice::from_ref(&chat.id));
    assert_eq!(env.app.list_agent_runs().len(), 2);
    assert_eq!(env.app.list_agent_runs()[0].id, second.id);
}

#[test]
fn failed_agent_run_marks_captures_failed_with_the_reason() {
    let env = env();
    env.install_agent("claude", FAILING_AGENT);
    let capture = env.app.add_capture(page("Entropy")).unwrap();
    let run = env.app.process_inbox_blocking().unwrap();
    assert_eq!(run.status, RunStatus::Failed);
    let error = run.error.unwrap();
    assert!(
        error.contains("status 1") && error.contains("not logged in"),
        "{error}"
    );
    let after = env.app.list_captures().unwrap().remove(0);
    assert_eq!(after.id, capture.id);
    assert_eq!(after.status, CaptureStatus::Failed);
    assert!(after.error.unwrap().contains("not logged in"));
    assert!(env.app.get_graph().unwrap().nodes.is_empty());
    assert!(env
        .app
        .get_agent_log(&run.id)
        .unwrap()
        .contains("[stderr] Error: not logged in"));
}

#[test]
fn batches_are_capped() {
    let env = env();
    env.install_agent("claude", FAKE_AGENT);
    for i in 0..INGEST_BATCH_SIZE + 2 {
        env.app.add_capture(page(&format!("Topic {i}"))).unwrap();
    }
    let run = env.app.process_inbox_blocking().unwrap();
    assert_eq!(run.capture_ids.len(), INGEST_BATCH_SIZE);
    let captures = env.app.list_captures().unwrap();
    let pending: Vec<_> = captures
        .iter()
        .filter(|c| c.status == CaptureStatus::Pending)
        .collect();
    assert_eq!(pending.len(), 2);
    // The newest two are the ones left over.
    assert_eq!(pending[0].title, format!("Topic {}", INGEST_BATCH_SIZE + 1));
    assert_eq!(
        captures
            .iter()
            .filter(|c| c.status == CaptureStatus::Processed)
            .count(),
        INGEST_BATCH_SIZE
    );
    assert_eq!(
        env.app.get_review_stats().unwrap().total_cards as usize,
        2 * INGEST_BATCH_SIZE
    );
}

#[test]
fn background_run_can_be_cancelled_and_blocks_a_second_run() {
    let env = env();
    env.install_agent("claude", SLOW_AGENT);
    let capture = env.app.add_capture(page("Entropy")).unwrap();
    env.drain();

    let started = Instant::now();
    let run = env.app.process_inbox().unwrap();
    assert_eq!(run.status, RunStatus::Running);
    assert_eq!(env.app.active_run_id().as_deref(), Some(run.id.as_str()));
    assert_eq!(
        env.app.list_captures().unwrap()[0].status,
        CaptureStatus::Processing
    );
    assert!(matches!(env.app.process_inbox(), Err(Error::AgentBusy)));
    assert!(matches!(env.app.reorganize(), Err(Error::AgentBusy)));
    assert!(matches!(
        env.app.retry_capture(&capture.id),
        Err(Error::AgentBusy)
    ));
    // The vault cannot be switched mid-run, but other settings can change.
    let mut moved = env.app.get_settings();
    moved.vault_path = env.dir.path().join("other").to_string_lossy().into_owned();
    assert!(matches!(env.app.set_settings(moved), Err(Error::AgentBusy)));
    env.set(|s| s.new_cards_per_day = 5);

    env.wait_for("the agent to start", |e| {
        matches!(e, Event::AgentLog { .. })
    });
    assert!(env.app.cancel_agent_run());
    let events = env.wait_for_run_end();
    assert!(started.elapsed() < Duration::from_secs(15));
    let Some(Event::AgentRunUpdated(finished)) = events.last() else {
        unreachable!()
    };
    assert_eq!(finished.status, RunStatus::Cancelled);
    assert_eq!(finished.id, run.id);
    // A cancelled capture goes back to pending rather than failed.
    assert_eq!(
        env.app.list_captures().unwrap()[0].status,
        CaptureStatus::Pending
    );
    assert_eq!(env.app.active_run_id(), None);
    assert!(!env.app.cancel_agent_run());
    assert_eq!(env.app.list_agent_runs()[0].status, RunStatus::Cancelled);
}

#[test]
fn agent_timeout_fails_the_run() {
    let env = env();
    env.install_agent("claude", SLOW_AGENT);
    env.app.set_agent_timeout(Duration::from_millis(300));
    env.app.add_capture(page("Entropy")).unwrap();
    let run = env.app.process_inbox_blocking().unwrap();
    assert_eq!(run.status, RunStatus::Failed);
    assert!(run.error.unwrap().contains("timed out"));
    let capture = env.app.list_captures().unwrap().remove(0);
    assert_eq!(capture.status, CaptureStatus::Failed);
    assert!(capture.error.unwrap().contains("timed out"));
}

#[test]
fn auto_process_runs_after_capture_and_drains_the_inbox() {
    let env = env();
    env.install_agent("claude", FAKE_AGENT);
    // Queue more than one batch while auto-processing is off...
    for i in 0..INGEST_BATCH_SIZE {
        env.app.add_capture(page(&format!("Topic {i}"))).unwrap();
    }
    env.set(|s| s.auto_process = true);
    env.drain();
    // ...then one more capture kicks off the agent, which keeps going until
    // the inbox is empty.
    env.app.add_capture(page("One more")).unwrap();
    let mut finished = 0;
    while finished < 2 {
        env.wait_for_run_end();
        finished += 1;
    }
    env.wait_for("the final vault change", |e| *e == Event::VaultChanged);
    let deadline = Instant::now() + Duration::from_secs(5);
    while env.app.active_run_id().is_some() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    let captures = env.app.list_captures().unwrap();
    assert_eq!(captures.len(), INGEST_BATCH_SIZE + 1);
    assert!(
        captures
            .iter()
            .all(|c| c.status == CaptureStatus::Processed),
        "{captures:#?}"
    );
    let runs = env.app.list_agent_runs();
    assert_eq!(runs.len(), 2);
    assert_eq!(runs[1].capture_ids.len(), INGEST_BATCH_SIZE);
    assert_eq!(runs[0].capture_ids.len(), 1);
}

#[test]
fn auto_process_without_an_agent_just_keeps_the_capture_pending() {
    let env = env();
    env.set(|s| s.auto_process = true);
    let capture = env.app.add_capture(page("Entropy")).unwrap();
    assert_eq!(capture.status, CaptureStatus::Pending);
    assert!(env.app.list_agent_runs().is_empty());
}

#[test]
fn reorganize_run() {
    let env = env();
    env.install_agent("claude", REORG_AGENT);
    env.set(|s| s.agent_web_access = false);
    env.app.add_capture(page("Entropy")).unwrap();
    let run = env.app.reorganize_blocking().unwrap();
    assert_eq!(run.kind, RunKind::Reorganize);
    assert_eq!(run.status, RunStatus::Succeeded);
    assert!(run.capture_ids.is_empty());
    assert_eq!(run.summary.as_deref(), Some("Merged nothing."));
    // Captures are not touched by a reorganize run.
    assert_eq!(
        env.app.list_captures().unwrap()[0].status,
        CaptureStatus::Pending
    );
    let args = fs::read_to_string(env.vault_dir().join(".postgrad/last-args.txt")).unwrap();
    assert!(args.contains("Merge duplicate concepts"));
    assert!(
        args.trim_end().ends_with(
            "--tools\nRead,Write,Edit,Glob,Grep\n--allowedTools\nRead\nWrite\nEdit\nGlob\nGrep"
        ),
        "web tools omitted"
    );
    assert_eq!(env.app.get_graph().unwrap().nodes[0].id, "concepts/Tidy");
}

#[test]
fn switching_vaults() {
    let env = env();
    env.app.add_capture(page("Entropy")).unwrap();
    fs::write(
        env.vault_dir().join("concepts/a.md"),
        "# A\n\n## Flashcards\nQ: q?\nA: a\n",
    )
    .unwrap();
    assert_eq!(env.app.get_review_stats().unwrap().total_cards, 1);
    env.drain();

    let other = env.dir.path().join("second vault");
    env.set(|s| s.vault_path = other.to_string_lossy().into_owned());
    let events = env.drain();
    assert!(matches!(events[0], Event::SettingsChanged(_)));
    assert_eq!(events[1], Event::VaultChanged);
    assert!(other.join("CLAUDE.md").is_file());
    assert!(env.app.list_captures().unwrap().is_empty());
    assert_eq!(env.app.get_review_stats().unwrap().total_cards, 0);
    assert!(env.app.get_graph().unwrap().nodes.is_empty());
    // Per-vault settings were carried over into the new vault.
    assert!(!env.app.get_settings().auto_process);

    // The choice persists, and the first vault is intact.
    let reopened = Postgrad::open(env.config_dir()).unwrap();
    assert_eq!(reopened.get_settings().vault_path, other.to_string_lossy());
    env.set(|s| s.vault_path = env.vault_dir().to_string_lossy().into_owned());
    assert_eq!(env.app.list_captures().unwrap().len(), 1);
    assert_eq!(env.app.get_review_stats().unwrap().total_cards, 1);
}

#[test]
fn reopening_recovers_from_an_interrupted_run() {
    let env = env();
    env.install_agent("claude", SLOW_AGENT);
    let capture = env.app.add_capture(page("Entropy")).unwrap();
    let run = env.app.process_inbox().unwrap();
    // Simulate the app dying mid-run: a second instance opens the same vault
    // while the index still says "running" and the capture "processing".
    let reopened = Postgrad::open(env.config_dir()).unwrap();
    reopened.set_agent_paths(Some(DetectedAgents::default()));
    let runs = reopened.list_agent_runs();
    assert_eq!(runs[0].id, run.id);
    assert_eq!(runs[0].status, RunStatus::Failed);
    assert!(runs[0].error.as_deref().unwrap().contains("interrupted"));
    let recovered = reopened.list_captures().unwrap().remove(0);
    assert_eq!(
        (recovered.id, recovered.status),
        (capture.id, CaptureStatus::Pending)
    );
    env.app.cancel_agent_run();
    env.wait_for_run_end();
}

/// `CLAUDE.md` exactly as the first version of postgrad installed it.
const CONVENTIONS_V1: &str = include_str!("fixtures/conventions-v1.md");

/// Folds the one source note into the concept it links, the way the
/// reorganize prompt asks, and marks it for removal.
const FOLDING_AGENT: &str = r#"#!/bin/sh
cat > concepts/Entropy.md <<EOF2
---
title: Entropy
sources:
  - title: Entropy (Wikipedia)
    url: https://en.wikipedia.org/wiki/Entropy
    capture: c1
---

# Entropy

A measure of disorder.
EOF2
sed -e 's/^capture: c1$/&\
trash: true/' 'sources/Entropy (Wikipedia).md' > x.tmp && mv x.tmp 'sources/Entropy (Wikipedia).md'
echo '{"type":"result","subtype":"success","is_error":false,"result":"Folded one source note away."}'
"#;

#[test]
fn an_older_vault_gets_the_new_conventions_and_keeps_its_source_notes_until_reorganized() {
    let env = env();
    let vault = env.vault_dir();
    let current = fs::read_to_string(vault.join("CLAUDE.md")).unwrap();
    assert!(current.starts_with("<!-- postgrad-conventions v3 "));
    assert!(!CONVENTIONS_V1.contains("trash: true") && CONVENTIONS_V1.contains("## Source notes"));

    // The vault as an earlier version left it: the old conventions (one
    // copy untouched, one edited by the owner) and a source note.
    fs::write(vault.join("CLAUDE.md"), CONVENTIONS_V1).unwrap();
    let edited = format!("{CONVENTIONS_V1}\nMy own rule.\n");
    fs::write(vault.join("AGENTS.md"), &edited).unwrap();
    fs::create_dir_all(vault.join("sources")).unwrap();
    fs::write(
        vault.join("sources/entropy-wikipedia.md"),
        "---\ntitle: Entropy (Wikipedia)\nurl: https://en.wikipedia.org/wiki/Entropy\ncapture: c1\n---\n\n# Entropy (Wikipedia)\n\nTeaches [[Entropy]].\n",
    )
    .unwrap();
    fs::write(
        vault.join("concepts/entropy.md"),
        "---\ntitle: Entropy\n---\n\n# Entropy\n\nA measure of disorder. From [[Entropy (Wikipedia)]].\n",
    )
    .unwrap();

    let app = Postgrad::open(env.config_dir()).unwrap();
    // The untouched copy is replaced by the new conventions; the owner's
    // edited copy is kept.
    let upgraded = fs::read_to_string(vault.join("CLAUDE.md")).unwrap();
    assert_eq!(upgraded, current);
    assert!(upgraded.contains("## Provenance") && upgraded.contains("trash: true"));
    assert!(!upgraded.contains("## Source notes"));
    assert_eq!(fs::read_to_string(vault.join("AGENTS.md")).unwrap(), edited);

    // The old source note is still a note, shown as a source. Like every
    // note, it is now named after its title.
    let graph = app.get_graph().unwrap();
    assert_eq!(graph.nodes.len(), 2);
    let source = graph
        .nodes
        .iter()
        .find(|n| n.id == "sources/Entropy (Wikipedia)")
        .unwrap();
    assert_eq!(source.kind, NoteKind::Source);
    assert_eq!(source.title, "Entropy (Wikipedia)");
    assert_eq!(graph.edges.len(), 1);
    assert_eq!(
        app.get_note("sources/entropy-wikipedia").unwrap().kind,
        NoteKind::Source
    );
    assert!(app.get_note("concepts/entropy").unwrap().sources.is_empty());

    // Reorganizing folds it into the concept; the note the agent marked
    // goes to the trash, not away.
    let path = env.dir.path().join("bin/claude");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, FOLDING_AGENT).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    app.set_agent_paths(Some(DetectedAgents {
        claude: Some(path.to_string_lossy().into_owned()),
        codex: None,
    }));
    let run = app.reorganize_blocking().unwrap();
    assert_eq!(run.status, RunStatus::Succeeded, "{run:?}");
    let graph = app.get_graph().unwrap();
    assert_eq!(graph.nodes.len(), 1);
    assert_eq!(graph.nodes[0].id, "concepts/Entropy");
    assert!(app.broken_links().unwrap().is_empty());
    assert!(!vault.join("sources/Entropy (Wikipedia).md").exists());
    let trashed = fs::read_to_string(vault.join(".trash/sources/Entropy (Wikipedia).md")).unwrap();
    assert!(trashed.contains("Teaches [[Entropy]].") && !trashed.contains("trash:"));
    assert_eq!(
        app.get_note("concepts/entropy").unwrap().sources,
        [NoteSource {
            title: "Entropy (Wikipedia)".into(),
            url: Some("https://en.wikipedia.org/wiki/Entropy".into()),
            capture: Some("c1".into()),
        }]
    );
}
