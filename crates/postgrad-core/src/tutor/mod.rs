//! Socratic tutoring sessions: a conversation with the user's agent CLI,
//! grounded in the notes of the vault, that tracks a skill map with levels
//! 0-5 per subskill.
//!
//! The method and most of the tutor's instructions come from Jane Street's
//! `socratic-tutor` skill (MIT; see `templates/third-party/`).

pub mod prompt;
pub mod skillmap;
pub mod store;
pub mod stream;

use serde::{Deserialize, Serialize};

use crate::agent::AgentKind;

/// The level every subskill has to reach unless the user asks otherwise.
pub const DEFAULT_TARGET_LEVEL: u8 = 4;
pub const MAX_LEVEL: u8 = 5;

/// One subskill of a session's skill map.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TutorSkill {
    pub name: String,
    /// 0 unaware, 1 heard of it, 2 can follow along, 3 can do with help,
    /// 4 can do independently, 5 can teach it.
    pub level: u8,
    /// Id of the vault note this subskill corresponds to, when there is one.
    pub note: Option<String>,
    /// The subskill being worked on now.
    pub focus: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TutorStatus {
    /// Waiting for the user.
    Idle,
    /// The tutor's turn is running.
    Thinking,
    /// The last turn failed; sending a message tries again.
    Failed,
}

/// What a chat session is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TutorKind {
    /// A Socratic tutoring session: the agent reads the notes and changes
    /// nothing.
    #[default]
    Tutor,
    /// The graph chat: the agent changes the vault as the owner asks.
    Curator,
}

/// The title of a graph chat until the user's first message names it.
pub const CURATOR_TITLE: &str = "Graph chat";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TutorSession {
    pub id: String,
    /// Sessions stored before the graph chat existed have no kind: they are
    /// tutoring sessions.
    #[serde(default)]
    pub kind: TutorKind,
    pub title: String,
    /// Empty for a graph chat that was started without one.
    pub topic: String,
    /// The notes the session covers.
    pub note_ids: Vec<String>,
    /// The CLI holding the conversation; fixed for the life of the session.
    pub agent: AgentKind,
    /// RFC 3339, UTC.
    pub created_at: String,
    pub updated_at: String,
    pub status: TutorStatus,
    pub target_level: u8,
    pub skills: Vec<TutorSkill>,
    /// Progress towards the target, 0 to 1. See [`overall`].
    pub overall: f32,
    /// The final assessment has been passed.
    pub completed: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TutorRole {
    User,
    Tutor,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TutorMessage {
    pub id: String,
    pub role: TutorRole,
    /// Markdown, without the skill map block.
    pub text: String,
    /// RFC 3339, UTC.
    pub created_at: String,
}

/// A session with its conversation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TutorTranscript {
    pub session: TutorSession,
    pub messages: Vec<TutorMessage>,
}

/// Progress towards the target level: the mean over the subskills of
/// `min(level, target) / target`. 0 when there are no subskills.
pub fn overall(skills: &[TutorSkill], target_level: u8) -> f32 {
    let target = target_level.clamp(1, MAX_LEVEL);
    if skills.is_empty() {
        return 0.0;
    }
    let reached: u32 = skills
        .iter()
        .map(|skill| u32::from(skill.level.min(target)))
        .sum();
    reached as f32 / (skills.len() as f32 * f32::from(target))
}

impl TutorSession {
    /// Replaces the skill map with what the tutor reported.
    pub fn apply(&mut self, map: skillmap::SkillMap) {
        self.skills = map.skills;
        if let Some(target) = map.target_level {
            self.target_level = target;
        }
        if let Some(completed) = map.completed {
            self.completed = completed;
        }
        self.overall = overall(&self.skills, self.target_level);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn skill(level: u8) -> TutorSkill {
        TutorSkill {
            name: format!("s{level}"),
            level,
            note: None,
            focus: false,
        }
    }

    #[test]
    fn overall_is_the_capped_mean_over_the_target() {
        assert_eq!(overall(&[], 4), 0.0);
        assert_eq!(overall(&[skill(0), skill(0)], 4), 0.0);
        assert_eq!(overall(&[skill(4), skill(2)], 4), 0.75);
        // Levels above the target count as the target.
        assert_eq!(overall(&[skill(5), skill(4)], 4), 1.0);
        assert_eq!(overall(&[skill(5), skill(0)], 5), 0.5);
        // A nonsensical target cannot divide by zero.
        assert_eq!(overall(&[skill(3)], 0), 1.0);
    }

    #[test]
    fn json_contract() {
        let session = TutorSession {
            id: "20260301T101502-0000000001".into(),
            kind: TutorKind::Tutor,
            title: "Entropy".into(),
            topic: "Entropy".into(),
            note_ids: vec!["concepts/entropy".into()],
            agent: AgentKind::Claude,
            created_at: "2026-03-01T10:15:02Z".into(),
            updated_at: "2026-03-01T10:16:00Z".into(),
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
        assert_eq!(
            serde_json::to_value(&session).unwrap(),
            json!({
                "id": "20260301T101502-0000000001",
                "kind": "tutor",
                "title": "Entropy",
                "topic": "Entropy",
                "noteIds": ["concepts/entropy"],
                "agent": "claude",
                "createdAt": "2026-03-01T10:15:02Z",
                "updatedAt": "2026-03-01T10:16:00Z",
                "status": "thinking",
                "targetLevel": 4,
                "skills": [{ "name": "Definition", "level": 2, "note": "concepts/entropy", "focus": true }],
                "overall": 0.5,
                "completed": false,
                "error": null
            })
        );
        let message = TutorMessage {
            id: "m1".into(),
            role: TutorRole::Tutor,
            text: "What is entropy?".into(),
            created_at: "2026-03-01T10:16:00Z".into(),
        };
        assert_eq!(
            serde_json::to_value(TutorTranscript {
                session,
                messages: vec![message]
            })
            .unwrap()["messages"],
            json!([{ "id": "m1", "role": "tutor", "text": "What is entropy?", "createdAt": "2026-03-01T10:16:00Z" }])
        );
        assert_eq!(serde_json::to_value(TutorRole::User).unwrap(), "user");
        assert_eq!(serde_json::to_value(TutorKind::Curator).unwrap(), "curator");
        assert_eq!(serde_json::to_value(TutorStatus::Failed).unwrap(), "failed");
        assert_eq!(serde_json::to_value(TutorStatus::Idle).unwrap(), "idle");
    }
}
