use serde::{Serialize, Serializer};

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("database error: {0}")]
    Db(#[from] rusqlite::Error),
    #[error("not found: {0}")]
    NotFound(String),
    #[error("invalid input: {0}")]
    Invalid(String),
    #[error("no agent CLI found: install Claude Code (`claude`) or Codex (`codex`)")]
    NoAgent,
    #[error("an agent run is already in progress")]
    AgentBusy,
    #[error("the tutor is still replying")]
    TutorBusy,
    #[error("the graph chat is changing the vault: wait for its reply to finish")]
    CuratorBusy,
    #[error("there are no pending captures to process")]
    NothingToProcess,
    #[error("agent error: {0}")]
    Agent(String),
}

/// Errors cross the Tauri boundary as plain strings.
impl Serialize for Error {
    fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serializes_as_message_string() {
        let json = serde_json::to_string(&Error::NotFound("note x".into())).unwrap();
        assert_eq!(json, "\"not found: note x\"");
        assert_eq!(
            serde_json::to_string(&Error::AgentBusy).unwrap(),
            "\"an agent run is already in progress\""
        );
    }
}
