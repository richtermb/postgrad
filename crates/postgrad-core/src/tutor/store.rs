//! Tutor sessions on disk: `<vault>/.postgrad/tutor/<session id>.json` holds
//! the session, its messages and the agent CLI's own id of the conversation;
//! `<session id>.log` next to it is the raw output of every turn.

use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use super::{TutorMessage, TutorSession, TutorSkill, TutorStatus};
use crate::capture::validate_id;
use crate::error::{Error, Result};
use crate::notes::VaultIndex;
use crate::vault::{atomic_write, Vault};

/// Everything kept about one session.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredSession {
    pub session: TutorSession,
    pub messages: Vec<TutorMessage>,
    /// Claude Code's session id or Codex's thread id; `None` until a turn
    /// has reported it.
    #[serde(default)]
    pub agent_session_id: Option<String>,
}

pub fn dir(vault: &Vault) -> PathBuf {
    vault.state_dir().join("tutor")
}

fn path(vault: &Vault, id: &str) -> PathBuf {
    dir(vault).join(format!("{id}.json"))
}

pub fn log_path(vault: &Vault, id: &str) -> PathBuf {
    dir(vault).join(format!("{id}.log"))
}

pub fn load(vault: &Vault, id: &str) -> Result<StoredSession> {
    validate_id(id)?;
    let not_found = || Error::NotFound(format!("tutor session {id}"));
    let bytes = fs::read(path(vault, id)).map_err(|_| not_found())?;
    let stored: StoredSession = serde_json::from_slice(&bytes)?;
    // The file name is the identity.
    if stored.session.id != id {
        return Err(not_found());
    }
    Ok(stored)
}

pub fn save(vault: &Vault, stored: &StoredSession) -> Result<()> {
    validate_id(&stored.session.id)?;
    atomic_write(
        &path(vault, &stored.session.id),
        &serde_json::to_vec_pretty(stored)?,
    )
}

/// Removes a session and its log.
pub fn delete(vault: &Vault, id: &str) -> Result<()> {
    validate_id(id)?;
    fs::remove_file(path(vault, id)).map_err(|_| Error::NotFound(format!("tutor session {id}")))?;
    let _ = fs::remove_file(log_path(vault, id));
    Ok(())
}

/// Every readable session, newest first. Unreadable files are skipped.
pub fn load_all(vault: &Vault) -> Vec<StoredSession> {
    let mut sessions: Vec<StoredSession> = fs::read_dir(dir(vault))
        .into_iter()
        .flatten()
        .filter_map(|entry| entry.ok())
        .filter_map(|entry| {
            let path = entry.path();
            if path.extension()? != "json" {
                return None;
            }
            load(vault, path.file_stem()?.to_str()?).ok()
        })
        .collect();
    sessions.sort_by(|a, b| {
        b.session
            .created_at
            .cmp(&a.session.created_at)
            .then_with(|| b.session.id.cmp(&a.session.id))
    });
    sessions
}

/// Sessions that were `thinking` when the app last stopped have no turn
/// running any more: marks them failed, so that the next message resumes the
/// conversation. Returns the sessions that were changed.
pub fn recover_interrupted(vault: &Vault) -> Vec<TutorSession> {
    let mut changed = Vec::new();
    for mut stored in load_all(vault) {
        if stored.session.status != TutorStatus::Thinking {
            continue;
        }
        stored.session.status = TutorStatus::Failed;
        stored.session.error =
            Some("interrupted: the app quit while the tutor was replying".to_string());
        if save(vault, &stored).is_ok() {
            changed.push(stored.session);
        }
    }
    changed
}

/// Rewrites the note references of every session (the notes it covers and
/// the notes of its skill map) to the ids those notes have now: notes get
/// renamed. References that match no note are kept. Returns the sessions
/// that were changed. The caller holds whatever serializes session writes.
pub fn canonicalize_refs(vault: &Vault, index: &VaultIndex) -> Vec<TutorSession> {
    let canonical = |reference: &str| index.find(reference).map(|note| note.id.clone());
    let mut changed = Vec::new();
    for mut stored in load_all(vault) {
        let before = (
            stored.session.note_ids.clone(),
            stored.session.skills.clone(),
        );
        let mut note_ids: Vec<String> = Vec::new();
        for id in &stored.session.note_ids {
            let id = canonical(id).unwrap_or_else(|| id.clone());
            if !note_ids.contains(&id) {
                note_ids.push(id);
            }
        }
        stored.session.note_ids = note_ids;
        canonicalize_skills(&mut stored.session.skills, index);
        if (&stored.session.note_ids, &stored.session.skills) != (&before.0, &before.1)
            && save(vault, &stored).is_ok()
        {
            changed.push(stored.session);
        }
    }
    changed
}

/// Points each subskill's `note` at the id the note has now, when it is
/// written some other way (an old id, a title, a path with `.md`).
pub fn canonicalize_skills(skills: &mut [TutorSkill], index: &VaultIndex) {
    for skill in skills {
        if let Some(note) = skill.note.as_deref().and_then(|note| index.find(note)) {
            skill.note = Some(note.id.clone());
        }
    }
}

/// For every note a session's skill map points at: the highest level any
/// session records for it. Keys are lowercase note ids.
pub fn mastery(vault: &Vault) -> HashMap<String, u8> {
    let mut levels: HashMap<String, u8> = HashMap::new();
    for stored in load_all(vault) {
        for skill in &stored.session.skills {
            if let Some(note) = &skill.note {
                let level = levels.entry(note.to_lowercase()).or_insert(0);
                *level = (*level).max(skill.level);
            }
        }
    }
    levels
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::AgentKind;
    use crate::tutor::{TutorRole, TutorSkill};

    fn vault() -> (tempfile::TempDir, Vault) {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::new(dir.path());
        vault.init().unwrap();
        (dir, vault)
    }

    fn stored(id: &str, status: TutorStatus, skills: &[(&str, u8)]) -> StoredSession {
        StoredSession {
            session: TutorSession {
                id: id.into(),
                kind: Default::default(),
                title: "T".into(),
                topic: "T".into(),
                note_ids: vec![],
                agent: AgentKind::Claude,
                created_at: format!("2026-03-01T10:00:{}Z", &id[id.len() - 2..]),
                updated_at: "2026-03-01T10:00:00Z".into(),
                status,
                target_level: 4,
                skills: skills
                    .iter()
                    .map(|(note, level)| TutorSkill {
                        name: note.to_string(),
                        level: *level,
                        note: (!note.is_empty()).then(|| note.to_string()),
                        focus: false,
                    })
                    .collect(),
                overall: 0.0,
                completed: false,
                error: None,
            },
            messages: vec![TutorMessage {
                id: "m1".into(),
                role: TutorRole::Tutor,
                text: "Q?".into(),
                created_at: "2026-03-01T10:00:00Z".into(),
            }],
            agent_session_id: Some("agent-1".into()),
        }
    }

    #[test]
    fn save_load_list_delete() {
        let (_dir, vault) = vault();
        assert!(load_all(&vault).is_empty());
        let a = stored("s-01", TutorStatus::Idle, &[]);
        let b = stored("s-02", TutorStatus::Idle, &[]);
        save(&vault, &a).unwrap();
        save(&vault, &b).unwrap();
        assert_eq!(load(&vault, "s-01").unwrap(), a);
        assert_eq!(
            load_all(&vault)
                .iter()
                .map(|s| s.session.id.as_str())
                .collect::<Vec<_>>(),
            ["s-02", "s-01"]
        );
        // camelCase on disk, under .postgrad/tutor.
        let raw: serde_json::Value = serde_json::from_slice(
            &fs::read(vault.root().join(".postgrad/tutor/s-01.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(raw["agentSessionId"], "agent-1");
        assert_eq!(raw["session"]["targetLevel"], 4);
        assert_eq!(raw["messages"][0]["role"], "tutor");

        fs::write(log_path(&vault, "s-01"), "log").unwrap();
        delete(&vault, "s-01").unwrap();
        assert!(!log_path(&vault, "s-01").exists());
        assert!(matches!(load(&vault, "s-01"), Err(Error::NotFound(_))));
        assert!(matches!(delete(&vault, "s-01"), Err(Error::NotFound(_))));
        assert!(matches!(load(&vault, "../x"), Err(Error::Invalid(_))));
    }

    #[test]
    fn sessions_stored_without_a_kind_are_tutoring_sessions() {
        let (_dir, vault) = vault();
        let mut curator = stored("s-02", TutorStatus::Idle, &[]);
        curator.session.kind = crate::tutor::TutorKind::Curator;
        save(&vault, &curator).unwrap();
        save(&vault, &stored("s-01", TutorStatus::Idle, &[])).unwrap();

        // What a session file written before the graph chat looks like.
        let path = dir(&vault).join("s-01.json");
        let mut raw: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(raw["session"]["kind"], "tutor");
        raw["session"].as_object_mut().unwrap().remove("kind");
        fs::write(&path, serde_json::to_vec(&raw).unwrap()).unwrap();

        let old = load(&vault, "s-01").unwrap();
        assert_eq!(old.session.kind, crate::tutor::TutorKind::Tutor);
        assert_eq!(old.messages.len(), 1);
        assert_eq!(
            load(&vault, "s-02").unwrap().session.kind,
            crate::tutor::TutorKind::Curator
        );
        let raw: serde_json::Value =
            serde_json::from_slice(&fs::read(dir(&vault).join("s-02.json")).unwrap()).unwrap();
        assert_eq!(raw["session"]["kind"], "curator");
    }

    #[test]
    fn unreadable_and_misnamed_files_are_skipped() {
        let (_dir, vault) = vault();
        save(&vault, &stored("s-01", TutorStatus::Idle, &[])).unwrap();
        fs::write(dir(&vault).join("broken.json"), "{").unwrap();
        fs::copy(dir(&vault).join("s-01.json"), dir(&vault).join("copy.json")).unwrap();
        assert_eq!(load_all(&vault).len(), 1);
    }

    #[test]
    fn interrupted_sessions_become_failed_and_stay_resumable() {
        let (_dir, vault) = vault();
        save(&vault, &stored("s-01", TutorStatus::Thinking, &[])).unwrap();
        save(&vault, &stored("s-02", TutorStatus::Idle, &[])).unwrap();
        let changed = recover_interrupted(&vault);
        assert_eq!(changed.len(), 1);
        let recovered = load(&vault, "s-01").unwrap();
        assert_eq!(recovered.session.status, TutorStatus::Failed);
        assert!(recovered.session.error.unwrap().contains("interrupted"));
        assert_eq!(recovered.agent_session_id.as_deref(), Some("agent-1"));
        assert_eq!(recovered.messages.len(), 1);
        assert!(recover_interrupted(&vault).is_empty());
    }

    #[test]
    fn mastery_is_the_highest_level_per_note() {
        let (_dir, vault) = vault();
        save(
            &vault,
            &stored(
                "s-01",
                TutorStatus::Idle,
                &[("concepts/Entropy", 2), ("", 5), ("concepts/bit", 1)],
            ),
        )
        .unwrap();
        save(
            &vault,
            &stored("s-02", TutorStatus::Idle, &[("concepts/entropy", 4)]),
        )
        .unwrap();
        let mastery = mastery(&vault);
        assert_eq!(mastery.len(), 2);
        assert_eq!(mastery["concepts/entropy"], 4);
        assert_eq!(mastery["concepts/bit"], 1);
    }
}
