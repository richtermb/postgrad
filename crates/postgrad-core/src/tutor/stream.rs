//! Reading one tutor turn from the agent's JSON event stream: the text of
//! the tutor's message as it grows, and the CLI's id of the conversation.

use std::path::Path;

use serde_json::Value;

use crate::agent::runner::{Report, Stream};
use crate::agent::stream::StreamParser;
use crate::agent::AgentKind;

/// Feeds on the raw output lines of one turn.
#[derive(Debug, Clone)]
pub struct TutorStream {
    kind: AgentKind,
    /// Errors and the closing summary are read the same way as for any run.
    inner: StreamParser,
    session_id: Option<String>,
    /// The agent got as far as opening or resuming the conversation.
    started: bool,
    /// Text of the complete assistant messages of this turn, in order.
    finished: Vec<String>,
    /// Text streamed so far for the message that is still being written.
    partial: String,
    /// The result the CLI reports at the end of the turn.
    result: Option<String>,
}

impl TutorStream {
    pub fn new(kind: AgentKind, vault: &Path) -> Self {
        Self {
            kind,
            inner: StreamParser::new(kind, vault),
            session_id: None,
            started: false,
            finished: Vec::new(),
            partial: String::new(),
            result: None,
        }
    }

    /// Consumes one output line. Returns whether the tutor's text changed.
    pub fn feed(&mut self, stream: Stream, raw: &str) -> bool {
        self.inner.feed(stream, raw);
        if stream != Stream::Stdout {
            return false;
        }
        let trimmed = raw.trim();
        if !trimmed.starts_with('{') {
            return false;
        }
        let Ok(event) = serde_json::from_str::<Value>(trimmed) else {
            return false;
        };
        match self.kind {
            AgentKind::Claude => self.claude_event(&event),
            AgentKind::Codex => self.codex_event(&event),
        }
    }

    /// Claude Code's session id or Codex's thread id, once reported. Passing
    /// it back resumes the conversation in the next turn.
    pub fn session_id(&self) -> Option<&str> {
        self.session_id.as_deref()
    }

    /// Whether the agent opened (or resumed) the conversation at all. A
    /// resumed turn that ends without this has lost the conversation.
    pub fn started(&self) -> bool {
        self.started
    }

    /// What the line fed last showed the agent's tools doing ("Editing
    /// concepts/x.md"); see [`StreamParser::activity`].
    pub fn activity(&self) -> &[String] {
        self.inner.activity()
    }

    /// All assistant text of the turn so far, skill map block included.
    pub fn text(&self) -> String {
        let mut parts: Vec<&str> = self
            .finished
            .iter()
            .map(String::as_str)
            .filter(|part| !part.trim().is_empty())
            .collect();
        if !self.partial.trim().is_empty() {
            parts.push(&self.partial);
        }
        if parts.is_empty() {
            return self.result.clone().unwrap_or_default();
        }
        parts.join("\n\n")
    }

    fn claude_event(&mut self, event: &Value) -> bool {
        let kind = event["type"].as_str().unwrap_or_default();
        // Every event carries the session id; `system`/`init` is the first
        // and `result` the last. A failed resume has no `init`, and its
        // `result` only echoes the id that was asked for.
        let init = kind == "system" && event["subtype"] == "init";
        let good_result = kind == "result" && !event["is_error"].as_bool().unwrap_or(false);
        if init || good_result {
            self.started = true;
            if let Some(id) = event["session_id"].as_str().filter(|id| !id.is_empty()) {
                self.session_id = Some(id.to_string());
            }
        }
        // Messages of a sub-agent are not the tutor speaking.
        if !event["parent_tool_use_id"].is_null() {
            return false;
        }
        match kind {
            // Present with `--include-partial-messages`.
            "stream_event" => {
                let inner = &event["event"];
                let delta = &inner["delta"];
                if inner["type"] == "content_block_delta" && delta["type"] == "text_delta" {
                    if let Some(text) = delta["text"].as_str().filter(|text| !text.is_empty()) {
                        self.partial.push_str(text);
                        return true;
                    }
                }
                false
            }
            // The complete form of what was streamed (or, without partial
            // messages, the only form).
            "assistant" => {
                let texts: Vec<&str> = event["message"]["content"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|block| block["type"] == "text")
                    .filter_map(|block| block["text"].as_str())
                    .collect();
                if texts.is_empty() {
                    return false;
                }
                self.finished
                    .extend(texts.iter().map(|text| text.to_string()));
                self.partial.clear();
                true
            }
            "result" => {
                let failed = event["is_error"].as_bool().unwrap_or(false);
                if let Some(text) = event["result"].as_str().filter(|_| !failed) {
                    self.result = Some(text.to_string());
                }
                false
            }
            _ => false,
        }
    }

    fn codex_event(&mut self, event: &Value) -> bool {
        match event["type"].as_str().unwrap_or_default() {
            "thread.started" => {
                self.started = true;
                if let Some(id) = event["thread_id"].as_str().filter(|id| !id.is_empty()) {
                    self.session_id = Some(id.to_string());
                }
                false
            }
            "turn.started" => {
                self.started = true;
                false
            }
            // `codex exec --json` reports an agent message once, complete.
            "item.completed" if event["item"]["type"] == "agent_message" => {
                match event["item"]["text"].as_str() {
                    Some(text) if !text.trim().is_empty() => {
                        self.finished.push(text.to_string());
                        true
                    }
                    _ => false,
                }
            }
            _ => false,
        }
    }
}

impl Report for TutorStream {
    fn summary(&self) -> Option<String> {
        self.inner.summary()
    }

    fn error(&self) -> Option<String> {
        self.inner.error()
    }

    fn reported_error(&self) -> bool {
        self.inner.reported_error()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn feed(stream: &mut TutorStream, value: Value) -> bool {
        stream.feed(Stream::Stdout, &value.to_string())
    }

    fn delta(text: &str) -> Value {
        json!({"type":"stream_event","event":{"type":"content_block_delta","index":0,
            "delta":{"type":"text_delta","text":text}},"session_id":"s1","parent_tool_use_id":null})
    }

    fn assistant(content: Value) -> Value {
        json!({"type":"assistant","message":{"role":"assistant","content":content},
            "parent_tool_use_id":null,"session_id":"s1"})
    }

    #[test]
    fn claude_partial_deltas_then_the_complete_message() {
        let mut s = TutorStream::new(AgentKind::Claude, Path::new("/v"));
        assert!(!feed(
            &mut s,
            json!({"type":"system","subtype":"init","session_id":"s1","model":"m"})
        ));
        assert_eq!(s.session_id(), Some("s1"));
        assert!(!feed(
            &mut s,
            json!({"type":"stream_event","event":{"type":"message_start"},"parent_tool_use_id":null})
        ));
        assert!(feed(&mut s, delta("What is ")));
        assert_eq!(s.text(), "What is ");
        assert!(feed(&mut s, delta("entropy?")));
        assert_eq!(s.text(), "What is entropy?");
        // Tool input streaming is not text.
        assert!(!feed(
            &mut s,
            json!({"type":"stream_event","event":{"type":"content_block_delta",
                "delta":{"type":"input_json_delta","partial_json":"{"}},"parent_tool_use_id":null})
        ));
        // The complete message replaces the streamed copy: no duplication.
        assert!(feed(
            &mut s,
            assistant(json!([{"type":"text","text":"What is entropy?"}]))
        ));
        assert_eq!(s.text(), "What is entropy?");
        assert!(!feed(
            &mut s,
            json!({"type":"result","subtype":"success","is_error":false,
                "result":"What is entropy?","session_id":"s1"})
        ));
        assert_eq!(s.text(), "What is entropy?");
        assert!(!s.reported_error());
    }

    #[test]
    fn claude_turn_with_tool_use_joins_all_assistant_text() {
        let mut s = TutorStream::new(AgentKind::Claude, Path::new("/v"));
        feed(&mut s, delta("Let me look."));
        feed(
            &mut s,
            assistant(json!([{"type":"text","text":"Let me look."}])),
        );
        assert!(!feed(
            &mut s,
            assistant(
                json!([{"type":"tool_use","id":"t","name":"Read","input":{"file_path":"/v/concepts/a.md"}}])
            )
        ));
        feed(
            &mut s,
            json!({"type":"user","message":{"content":[{"type":"tool_result","content":"# A"}]},"parent_tool_use_id":null}),
        );
        feed(&mut s, delta("First "));
        assert_eq!(s.text(), "Let me look.\n\nFirst ");
        feed(&mut s, delta("question?"));
        feed(
            &mut s,
            assistant(json!([{"type":"text","text":"First question?"}])),
        );
        assert_eq!(s.text(), "Let me look.\n\nFirst question?");
    }

    #[test]
    fn claude_without_partial_messages_and_result_only() {
        let mut s = TutorStream::new(AgentKind::Claude, Path::new("/v"));
        assert!(feed(
            &mut s,
            assistant(json!([{"type":"text","text":"Hello."}]))
        ));
        assert_eq!(s.text(), "Hello.");

        // Nothing but a result: its text is the message, its id the session.
        let mut s = TutorStream::new(AgentKind::Claude, Path::new("/v"));
        feed(
            &mut s,
            json!({"type":"result","subtype":"success","is_error":false,"result":"Only this.","session_id":"s9"}),
        );
        assert_eq!(s.text(), "Only this.");
        assert_eq!(s.session_id(), Some("s9"));
    }

    #[test]
    fn claude_sub_agent_text_and_errors() {
        let mut s = TutorStream::new(AgentKind::Claude, Path::new("/v"));
        assert!(!feed(
            &mut s,
            json!({"type":"assistant","message":{"content":[{"type":"text","text":"sub"}]},"parent_tool_use_id":"toolu_1"})
        ));
        assert_eq!(s.text(), "");
        feed(
            &mut s,
            json!({"type":"result","subtype":"success","is_error":true,"result":"Invalid API key · Please run /login","session_id":"s1"}),
        );
        assert!(s.reported_error());
        assert_eq!(s.error().unwrap(), "Invalid API key · Please run /login");
        // An error result is not a message from the tutor.
        assert_eq!(s.text(), "");
        // Noise is ignored.
        assert!(!s.feed(Stream::Stdout, "not json"));
        assert!(!s.feed(Stream::Stderr, &delta("x").to_string()));
    }

    #[test]
    fn codex_thread_id_and_whole_messages() {
        let mut s = TutorStream::new(AgentKind::Codex, Path::new("/v"));
        assert!(!feed(
            &mut s,
            json!({"type":"thread.started","thread_id":"0199-abc"})
        ));
        assert_eq!(s.session_id(), Some("0199-abc"));
        assert!(!feed(&mut s, json!({"type":"turn.started"})));
        assert!(!feed(
            &mut s,
            json!({"type":"item.completed","item":{"id":"item_0","type":"reasoning","text":"thinking"}})
        ));
        assert!(!feed(
            &mut s,
            json!({"type":"item.started","item":{"id":"item_1","type":"command_execution","command":"cat concepts/a.md","aggregated_output":"","exit_code":null,"status":"in_progress"}})
        ));
        assert!(feed(
            &mut s,
            json!({"type":"item.completed","item":{"id":"item_2","type":"agent_message","text":"What is a bit?"}})
        ));
        assert!(!feed(
            &mut s,
            json!({"type":"turn.completed","usage":{"input_tokens":1,"cached_input_tokens":0,"output_tokens":1,"reasoning_output_tokens":0}})
        ));
        assert_eq!(s.text(), "What is a bit?");
        assert!(!s.reported_error());

        let mut s = TutorStream::new(AgentKind::Codex, Path::new("/v"));
        feed(
            &mut s,
            json!({"type":"turn.failed","error":{"message":"not logged in"}}),
        );
        assert!(s.reported_error());
        assert_eq!(s.text(), "");
    }

    #[test]
    fn a_resume_of_a_conversation_the_agent_lost_never_starts() {
        // What `claude --resume <unknown id>` prints (v2.1.358).
        let mut s = TutorStream::new(AgentKind::Claude, Path::new("/v"));
        s.feed(Stream::Stderr, "No conversation found with session ID: abc");
        feed(
            &mut s,
            json!({"type":"result","subtype":"error_during_execution","is_error":true,"session_id":"abc"}),
        );
        assert!(!s.started());
        assert_eq!(s.session_id(), None);
        assert!(s.reported_error());

        let mut s = TutorStream::new(AgentKind::Claude, Path::new("/v"));
        feed(
            &mut s,
            json!({"type":"system","subtype":"init","session_id":"s1"}),
        );
        assert!(s.started());
        let mut s = TutorStream::new(AgentKind::Codex, Path::new("/v"));
        assert!(!s.started());
        feed(&mut s, json!({"type":"turn.started"}));
        assert!(s.started());
    }

    #[test]
    fn activity_is_the_tool_lines_and_not_what_the_agent_says() {
        let mut s = TutorStream::new(AgentKind::Claude, Path::new("/v"));
        feed(
            &mut s,
            json!({"type":"system","subtype":"init","session_id":"s1","model":"m"}),
        );
        assert!(s.activity().is_empty());
        feed(
            &mut s,
            assistant(json!([
                {"type":"text","text":"Merging the two notes."},
                {"type":"tool_use","id":"t1","name":"Edit","input":{"file_path":"/v/concepts/a.md"}},
                {"type":"tool_use","id":"t2","name":"Grep","input":{"pattern":"[[B]]"}}
            ])),
        );
        assert_eq!(
            s.activity(),
            ["Editing concepts/a.md", "Searching notes for \"[[B]]\""]
        );
        // Only the line fed last counts.
        feed(&mut s, delta("Done."));
        assert!(s.activity().is_empty());
        feed(
            &mut s,
            json!({"type":"result","subtype":"success","is_error":false,"result":"Done.","session_id":"s1"}),
        );
        assert!(s.activity().is_empty());

        let mut s = TutorStream::new(AgentKind::Codex, Path::new("/v"));
        feed(
            &mut s,
            json!({"type":"item.completed","item":{"type":"file_change","changes":[
                {"path":"/v/concepts/a.md","kind":"update"},
                {"path":"/v/concepts/b.md","kind":"delete"}]}}),
        );
        assert_eq!(
            s.activity(),
            ["Editing concepts/a.md", "Deleting concepts/b.md"]
        );
        feed(
            &mut s,
            json!({"type":"item.completed","item":{"type":"agent_message","text":"Merged."}}),
        );
        assert!(s.activity().is_empty());
    }
}
