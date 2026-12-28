//! The file-name and link migration, through the `Postgrad` facade: a vault
//! written by an earlier version (notes under slugs, links by title) is
//! opened, and everything keyed by note id follows the notes.
#![cfg(unix)]

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use postgrad_core::notes::{extract_links, VaultIndex};
use postgrad_core::tutor::store::{self, StoredSession};
use postgrad_core::{
    AgentKind, CardState, DetectedAgents, Error, Event, NewCapture, Postgrad, TutorKind,
    TutorSession, TutorSkill, TutorStatus, Vault,
};

const HUGO: &str = "---\ntitle: Hugo Chávez\naliases: [Hugo Chavez]\n---\n\n# Hugo Chávez\n\nLed the [[Bolivarian Revolution]] in [[Venezuela]].\n\n## Flashcards\n\nQ: Which country did Hugo Chávez lead?\nA: Venezuela.\n\nQ: In which year was Hugo Chávez born?\nA: 1954.\n";
const REVOLUTION: &str = "---\ntitle: Bolivarian Revolution\naliases: [Chavismo]\n---\n\n# Bolivarian Revolution\n\nStarted by [[Hugo Chávez]] in 1999.\n\n## Flashcards\n\nQ: Who started the Bolivarian Revolution?\nA: Hugo Chávez.\n";
const VENEZUELA: &str = "---\ntitle: Venezuela\n---\n\n# Venezuela\n\nWhere [[Chavismo]] began, under [[Hugo Chavez|Chávez]].\n";

fn open(dir: &Path) -> Postgrad {
    let config_dir = dir.join("config");
    fs::create_dir_all(&config_dir).unwrap();
    fs::write(
        config_dir.join("config.json"),
        serde_json::json!({ "vaultPath": dir.join("vault") }).to_string(),
    )
    .unwrap();
    let app = Postgrad::open(&config_dir).unwrap();
    app.set_agent_paths(Some(DetectedAgents::default()));
    let mut settings = app.get_settings();
    settings.auto_process = false;
    app.set_settings(settings).unwrap();
    app
}

/// The links Obsidian would not resolve: it finds a target by file name
/// alone, ignoring case (or by path, for a link written as one). Titles and
/// aliases do not make a link resolve there.
fn obsidian_unresolved(vault_dir: &Path) -> Vec<(String, String)> {
    let index = VaultIndex::scan(&Vault::new(vault_dir)).unwrap();
    let ids: HashSet<String> = index.notes().iter().map(|n| n.id.to_lowercase()).collect();
    let stems: HashSet<&str> = ids
        .iter()
        .map(|id| id.rsplit('/').next().unwrap())
        .collect();
    let mut unresolved = Vec::new();
    for note in index.notes() {
        for target in extract_links(&note.body) {
            let lower = target.to_lowercase();
            let found = if lower.contains('/') {
                ids.contains(&lower)
            } else {
                stems.contains(lower.as_str())
            };
            if !found {
                unresolved.push((note.id.clone(), target));
            }
        }
    }
    unresolved
}

fn session(id: &str, note_ids: &[&str], skills: &[(&str, Option<&str>, u8)]) -> StoredSession {
    StoredSession {
        session: TutorSession {
            id: id.into(),
            kind: TutorKind::Tutor,
            title: "Venezuela".into(),
            topic: "Venezuela".into(),
            note_ids: note_ids.iter().map(|id| id.to_string()).collect(),
            agent: AgentKind::Claude,
            created_at: "2026-03-01T10:00:00Z".into(),
            updated_at: "2026-03-01T10:00:00Z".into(),
            status: TutorStatus::Idle,
            target_level: 4,
            skills: skills
                .iter()
                .map(|(name, note, level)| TutorSkill {
                    name: name.to_string(),
                    level: *level,
                    note: note.map(str::to_string),
                    focus: false,
                })
                .collect(),
            overall: 0.5,
            completed: false,
            error: None,
        },
        messages: Vec::new(),
        agent_session_id: Some("agent-1".into()),
    }
}

#[test]
fn opening_an_older_vault_makes_it_obsidian_native_and_keeps_everything() {
    let dir = tempfile::tempdir().unwrap();
    let vault_dir: PathBuf = dir.path().join("vault");
    let vault = Vault::new(&vault_dir);

    // ----- the vault as an earlier version left it ----------------------
    let app = open(dir.path());
    fs::write(vault_dir.join("concepts/hugo-chavez.md"), HUGO).unwrap();
    fs::write(
        vault_dir.join("concepts/bolivarian-revolution.md"),
        REVOLUTION,
    )
    .unwrap();
    fs::write(vault_dir.join("concepts/venezuela.md"), VENEZUELA).unwrap();

    let graph_before = app.get_graph().unwrap();
    assert_eq!((graph_before.nodes.len(), graph_before.edges.len()), (3, 3));
    assert!(app.broken_links().unwrap().is_empty());
    // In Obsidian, though, only the link whose target happens to be its
    // file name in another case works.
    assert_eq!(obsidian_unresolved(&vault_dir).len(), 4);

    // One card has been reviewed, one has not.
    let cards = app.get_note("concepts/hugo-chavez").unwrap().cards;
    assert_eq!(cards.len(), 2);
    let reviewed = app.grade_card(&cards[0].id, 4).unwrap();
    assert_eq!((reviewed.state, reviewed.reps), (CardState::Review, 1));
    let due = reviewed.due.clone().unwrap();
    let revolution_card = app
        .get_note("concepts/bolivarian-revolution")
        .unwrap()
        .cards[0]
        .clone();
    let revolution_due = app.grade_card(&revolution_card.id, 3).unwrap().due.unwrap();
    let stats_before = app.get_review_stats().unwrap();
    assert_eq!(stats_before.reviewed_today, 2);

    // A capture whose notes the agent listed, and a tutoring session and a
    // graph chat that refer to the notes by their ids.
    let capture = app
        .add_capture(NewCapture {
            app: "Safari".into(),
            title: "Hugo Chávez — Wikipedia".into(),
            ..Default::default()
        })
        .unwrap();
    let inbox = vault_dir.join(format!("inbox/{}.md", capture.id));
    let text = fs::read_to_string(&inbox).unwrap().replace(
        "status: pending",
        "status: processed\nnotes:\n  - concepts/hugo-chavez\n  - concepts/bolivarian-revolution.md",
    );
    assert!(text.contains("status: processed"));
    fs::write(&inbox, text).unwrap();
    store::save(
        &vault,
        &session(
            "s-tutor",
            &["concepts/hugo-chavez", "concepts/venezuela"],
            &[
                ("The man", Some("concepts/hugo-chavez"), 3),
                ("The movement", Some("concepts/bolivarian-revolution"), 2),
                ("Oil", None, 1),
                ("Gone", Some("concepts/removed-since"), 1),
            ],
        ),
    )
    .unwrap();
    let mut chat = session("s-chat", &["concepts/bolivarian-revolution"], &[]);
    chat.session.kind = TutorKind::Curator;
    store::save(&vault, &chat).unwrap();
    let mastery_before: Vec<Option<u8>> = app
        .get_graph()
        .unwrap()
        .nodes
        .iter()
        .map(|n| n.mastery)
        .collect();
    assert_eq!(mastery_before, [Some(2), Some(3), None]);
    drop(app);

    // The owner clicked `[[Bolivarian Revolution]]` in Obsidian, which made
    // an empty note of that name at the top of the vault.
    fs::write(vault_dir.join("Bolivarian Revolution.md"), "").unwrap();

    // ----- opened by this version ---------------------------------------
    let app = open(dir.path());
    let mut files: Vec<String> = ["concepts", ".trash"]
        .iter()
        .flat_map(|sub| fs::read_dir(vault_dir.join(sub)).unwrap())
        .map(|entry| vault.display_path(&entry.unwrap().path()))
        .collect();
    files.sort();
    assert_eq!(
        files,
        [
            ".trash/Bolivarian Revolution.md",
            "concepts/Bolivarian Revolution.md",
            "concepts/Hugo Chávez.md",
            "concepts/Venezuela.md",
        ]
    );
    assert!(!vault_dir.join("Bolivarian Revolution.md").exists());

    // Every link resolves the way Obsidian resolves links, and in the app.
    assert_eq!(obsidian_unresolved(&vault_dir), []);
    assert!(app.broken_links().unwrap().is_empty());
    assert_eq!(
        fs::read_to_string(vault_dir.join("concepts/Venezuela.md")).unwrap(),
        "---\ntitle: Venezuela\n---\n\n# Venezuela\n\nWhere [[Bolivarian Revolution|Chavismo]] began, under [[Hugo Chávez|Chávez]].\n"
    );

    // The graph has the same notes and edges, under the new ids, with the
    // same cards and the same mastery.
    let graph = app.get_graph().unwrap();
    assert_eq!(graph.nodes.len(), graph_before.nodes.len());
    assert_eq!(graph.edges.len(), graph_before.edges.len());
    let ids: Vec<&str> = graph.nodes.iter().map(|n| n.id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "concepts/Bolivarian Revolution",
            "concepts/Hugo Chávez",
            "concepts/Venezuela"
        ]
    );
    for (node, old) in graph.nodes.iter().zip(&graph_before.nodes) {
        assert_eq!(node.title, old.title);
        assert_eq!(node.card_count, old.card_count);
        assert_eq!(node.degree, old.degree);
    }
    let mastery: Vec<Option<u8>> = graph.nodes.iter().map(|n| n.mastery).collect();
    assert_eq!(mastery, mastery_before);

    // The reviewed cards kept their schedule and their history; the card
    // that was new is still new, and nothing was added or dropped.
    let note = app.get_note("concepts/Hugo Chávez").unwrap();
    assert_eq!(note.cards.len(), 2);
    assert_eq!(
        note.cards[0].question,
        "Which country did Hugo Chávez lead?"
    );
    assert_eq!(note.cards[0].due.as_deref(), Some(due.as_str()));
    assert_eq!(
        (note.cards[0].state, note.cards[0].reps),
        (CardState::Review, 1)
    );
    assert_eq!(note.cards[0].interval_days, reviewed.interval_days);
    assert_eq!(note.cards[0].note_id, "concepts/Hugo Chávez");
    assert_eq!(note.cards[1].state, CardState::New);
    let revolution = app.get_note("concepts/Bolivarian Revolution").unwrap();
    assert_eq!(
        revolution.cards[0].due.as_deref(),
        Some(revolution_due.as_str())
    );
    assert_eq!(revolution.cards[0].reps, 1);
    let stats = app.get_review_stats().unwrap();
    assert_eq!(stats, stats_before);
    // A card's id is derived from its note's id, so it changed with it.
    assert_ne!(note.cards[0].id, reviewed.id);
    assert!(matches!(
        app.grade_card(&reviewed.id, 3),
        Err(Error::NotFound(_))
    ));
    assert_eq!(app.grade_card(&note.cards[0].id, 3).unwrap().reps, 2);

    // An id from before the rename still finds its note.
    assert_eq!(
        app.get_note("concepts/hugo-chavez").unwrap().id,
        "concepts/Hugo Chávez"
    );
    assert_eq!(
        app.get_note("concepts/bolivarian-revolution.md")
            .unwrap()
            .id,
        "concepts/Bolivarian Revolution"
    );
    assert!(matches!(
        app.get_note("concepts/never-was"),
        Err(Error::NotFound(_))
    ));

    // The capture and the sessions point at the notes' new ids; what
    // pointed at nothing is as it was.
    assert_eq!(
        app.list_captures().unwrap()[0].notes,
        ["concepts/Hugo Chávez", "concepts/Bolivarian Revolution"]
    );
    assert!(fs::read_to_string(&inbox)
        .unwrap()
        .contains("notes: [\"concepts/Hugo Chávez\",\"concepts/Bolivarian Revolution\"]"));
    let tutor = app.tutor_get_session("s-tutor").unwrap().session;
    assert_eq!(
        tutor.note_ids,
        ["concepts/Hugo Chávez", "concepts/Venezuela"]
    );
    let skill_notes: Vec<Option<&str>> = tutor.skills.iter().map(|s| s.note.as_deref()).collect();
    assert_eq!(
        skill_notes,
        [
            Some("concepts/Hugo Chávez"),
            Some("concepts/Bolivarian Revolution"),
            None,
            Some("concepts/removed-since"),
        ]
    );
    assert_eq!(tutor.overall, 0.5);
    assert_eq!(
        app.tutor_get_session("s-chat").unwrap().session.note_ids,
        ["concepts/Bolivarian Revolution"]
    );

    // The owner can see what was done.
    let log = fs::read_to_string(vault_dir.join(".postgrad/migration.log")).unwrap();
    for line in [
        "trashed Bolivarian Revolution.md -> .trash/Bolivarian Revolution.md",
        "renamed concepts/hugo-chavez.md -> concepts/Hugo Chávez.md",
        "renamed concepts/bolivarian-revolution.md -> concepts/Bolivarian Revolution.md",
        "renamed concepts/venezuela.md -> concepts/Venezuela.md",
        "relinked concepts/Venezuela.md (2 links)",
        "kept the review history of 2 card(s) of concepts/Hugo Chávez.md",
        "updated the note references of chat session s-tutor",
        "updated the note references of chat session s-chat",
    ] {
        assert!(log.contains(line), "{line}\n{log}");
    }

    // ----- nothing more to do -------------------------------------------
    let snapshot = |dir: &Path| -> Vec<(PathBuf, Vec<u8>)> {
        let mut files: Vec<(PathBuf, Vec<u8>)> = walk(dir)
            .into_iter()
            .filter(|path| !path.ends_with("reviews.sqlite") && !path.ends_with("settings.json"))
            .map(|path| (path.clone(), fs::read(&path).unwrap()))
            .collect();
        files.sort();
        files
    };
    let before = snapshot(&vault_dir);
    let events = app.subscribe();
    assert!(!app.tidy_vault().unwrap());
    assert!(events.try_iter().next().is_none());
    drop(app);
    let app = open(dir.path());
    assert_eq!(snapshot(&vault_dir), before);
    assert_eq!(app.get_review_stats().unwrap().reviewed_today, 3);

    // ----- and it stays that way ----------------------------------------
    // Another click on a link Obsidian could not resolve, and a note
    // written under some other name with a link by alias, while the app
    // is running.
    fs::write(vault_dir.join("Chavismo.md"), "\n").unwrap();
    fs::write(
        vault_dir.join("concepts/pdvsa.md"),
        "---\ntitle: PDVSA\n---\n\n# PDVSA\n\nThe oil company of [[venezuela]], nationalised before [[Chavismo]].\n",
    )
    .unwrap();
    let events = app.subscribe();
    assert!(app.tidy_vault().unwrap());
    assert_eq!(events.try_iter().collect::<Vec<_>>(), [Event::VaultChanged]);
    assert!(vault_dir.join(".trash/Chavismo.md").is_file());
    assert_eq!(
        fs::read_to_string(vault_dir.join("concepts/PDVSA.md")).unwrap(),
        "---\ntitle: PDVSA\n---\n\n# PDVSA\n\nThe oil company of [[Venezuela]], nationalised before [[Bolivarian Revolution|Chavismo]].\n"
    );
    assert_eq!(obsidian_unresolved(&vault_dir), []);
    assert_eq!(app.get_graph().unwrap().nodes.len(), 4);
    assert!(!app.tidy_vault().unwrap());
}

fn walk(dir: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            files.extend(walk(&path));
        } else {
            files.push(path);
        }
    }
    files
}

#[test]
fn switching_to_another_vault_tidies_it_too() {
    let dir = tempfile::tempdir().unwrap();
    let app = open(dir.path());
    let other = dir.path().join("other");
    fs::create_dir_all(other.join("concepts")).unwrap();
    fs::write(
        other.join("concepts/shannon-entropy.md"),
        "---\ntitle: Shannon entropy\n---\n\nMeasured in [[bit|bits]].\n",
    )
    .unwrap();
    fs::write(
        other.join("concepts/bit.md"),
        "# Bit\n\nSee [[Shannon entropy]].\n",
    )
    .unwrap();
    let mut settings = app.get_settings();
    settings.vault_path = other.to_string_lossy().into_owned();
    app.set_settings(settings).unwrap();
    let ids: Vec<String> = app
        .get_graph()
        .unwrap()
        .nodes
        .into_iter()
        .map(|n| n.id)
        .collect();
    assert_eq!(ids, ["concepts/Bit", "concepts/Shannon entropy"]);
    assert_eq!(obsidian_unresolved(&other), []);
}
