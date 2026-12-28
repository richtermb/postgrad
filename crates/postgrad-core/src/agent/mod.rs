//! Detecting, launching and supervising the user's local agent CLI
//! (Claude Code or Codex).

pub mod command;
pub mod detect;
pub mod prompts;
pub mod runner;
pub mod runs;
pub mod stream;

use serde::{Deserialize, Serialize};

pub use command::{
    build_command, build_tutor_command, AgentCommand, AgentInvocation, ChatAccess, TutorInvocation,
};
pub use detect::{choose_agent, detect_agents, DetectedAgents};
pub use runner::{
    conclude, run_agent, run_process, AgentLine, CancelToken, ProcessEnd, Report, RunOptions,
    RunOutcome, Stream,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AgentKind {
    Claude,
    Codex,
}

impl AgentKind {
    /// Name of the executable.
    pub fn binary_name(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Codex => "codex",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RunKind {
    Ingest,
    Reorganize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RunStatus {
    Running,
    Succeeded,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentRun {
    pub id: String,
    pub kind: RunKind,
    /// RFC 3339, UTC.
    pub started_at: String,
    pub finished_at: Option<String>,
    pub status: RunStatus,
    pub agent: AgentKind,
    pub capture_ids: Vec<String>,
    /// The agent's own closing summary of what it did.
    pub summary: Option<String>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Permissions {
    pub screen_recording: bool,
    pub accessibility: bool,
}

/// App status. This crate fills in `agents`, `active_agent` and `vault_path`;
/// `permissions` and `listening` belong to the platform layer, which
/// overwrites the defaults (`false`) before returning the value to the UI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub permissions: Permissions,
    pub agents: DetectedAgents,
    pub active_agent: Option<AgentKind>,
    pub listening: bool,
    pub vault_path: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn agent_run_json_contract() {
        let run = AgentRun {
            id: "20260301T101502-aabbccdd".into(),
            kind: RunKind::Ingest,
            started_at: "2026-03-01T10:15:02Z".into(),
            finished_at: None,
            status: RunStatus::Running,
            agent: AgentKind::Claude,
            capture_ids: vec!["c1".into()],
            summary: None,
            error: None,
        };
        assert_eq!(
            serde_json::to_value(&run).unwrap(),
            json!({
                "id": "20260301T101502-aabbccdd",
                "kind": "ingest",
                "startedAt": "2026-03-01T10:15:02Z",
                "finishedAt": null,
                "status": "running",
                "agent": "claude",
                "captureIds": ["c1"],
                "summary": null,
                "error": null
            })
        );
        let back: AgentRun = serde_json::from_value(serde_json::to_value(&run).unwrap()).unwrap();
        assert_eq!(back, run);
    }

    #[test]
    fn status_json_contract() {
        let status = Status {
            permissions: Permissions::default(),
            agents: DetectedAgents {
                claude: Some("/opt/homebrew/bin/claude".into()),
                codex: None,
            },
            active_agent: Some(AgentKind::Claude),
            listening: false,
            vault_path: "/Users/me/postgrad".into(),
        };
        assert_eq!(
            serde_json::to_value(&status).unwrap(),
            json!({
                "permissions": { "screenRecording": false, "accessibility": false },
                "agents": { "claude": "/opt/homebrew/bin/claude", "codex": null },
                "activeAgent": "claude",
                "listening": false,
                "vaultPath": "/Users/me/postgrad"
            })
        );
    }
}
