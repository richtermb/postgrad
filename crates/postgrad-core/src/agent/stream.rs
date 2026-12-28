//! Interpreting the agents' JSON event streams: short human-readable
//! progress lines for the UI, and the final summary of a run.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};

use serde_json::Value;

use super::runner::Stream;
use super::AgentKind;
use crate::vault::display_relative;

const MAX_PROGRESS_CHARS: usize = 200;
const TAIL_LINES: usize = 5;

/// Feeds on raw output lines of one run.
#[derive(Debug, Clone)]
pub struct StreamParser {
    kind: AgentKind,
    vault: PathBuf,
    /// The vault with symlinks resolved: agents report resolved paths.
    canonical_vault: Option<PathBuf>,
    summary: Option<String>,
    error: Option<String>,
    /// The progress lines of the line fed last that describe a tool at work
    /// (a file read or written, a search), as opposed to what the agent said.
    activity: Vec<String>,
    stdout_tail: VecDeque<String>,
    stderr_tail: VecDeque<String>,
}

fn clip(text: &str, max: usize) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= max {
        flat
    } else {
        let mut out: String = flat.chars().take(max.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

fn push_tail(tail: &mut VecDeque<String>, line: &str) {
    if tail.len() == TAIL_LINES {
        tail.pop_front();
    }
    tail.push_back(line.trim_end().to_string());
}

fn join_tail(tail: &VecDeque<String>) -> Option<String> {
    (!tail.is_empty()).then(|| tail.iter().cloned().collect::<Vec<_>>().join("\n"))
}

fn text_of(value: &Value) -> Option<&str> {
    value.as_str().map(str::trim).filter(|s| !s.is_empty())
}

impl StreamParser {
    pub fn new(kind: AgentKind, vault: &Path) -> Self {
        Self {
            kind,
            vault: vault.to_path_buf(),
            canonical_vault: std::fs::canonicalize(vault).ok(),
            summary: None,
            error: None,
            activity: Vec::new(),
            stdout_tail: VecDeque::new(),
            stderr_tail: VecDeque::new(),
        }
    }

    /// Consumes one output line. Returns a progress line worth showing, if
    /// the line carries one.
    pub fn feed(&mut self, stream: Stream, raw: &str) -> Option<String> {
        self.activity.clear();
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return None;
        }
        if stream == Stream::Stderr {
            push_tail(&mut self.stderr_tail, trimmed);
            return Some(clip(trimmed, MAX_PROGRESS_CHARS));
        }
        let event = trimmed
            .starts_with('{')
            .then(|| serde_json::from_str::<Value>(trimmed).ok())
            .flatten();
        let Some(event) = event else {
            // Plain text on stdout: not the JSON protocol, show it as is.
            push_tail(&mut self.stdout_tail, trimmed);
            return Some(clip(trimmed, MAX_PROGRESS_CHARS));
        };
        let lines = match self.kind {
            AgentKind::Claude => self.claude_event(&event),
            AgentKind::Codex => self.codex_event(&event),
        };
        (!lines.is_empty()).then(|| lines.join("\n"))
    }

    /// What the line fed last showed the agent's tools doing ("Editing
    /// concepts/x.md"): the subset of its progress lines that is not the
    /// agent's own words or the start and end of the run.
    pub fn activity(&self) -> &[String] {
        &self.activity
    }

    /// The agent's closing message: Claude's `result` event, Codex's last
    /// agent message, else the last plain lines of stdout.
    pub fn summary(&self) -> Option<String> {
        self.summary
            .clone()
            .or_else(|| join_tail(&self.stdout_tail))
    }

    /// An error reported in the stream, else the tail of stderr.
    pub fn error(&self) -> Option<String> {
        self.error.clone().or_else(|| join_tail(&self.stderr_tail))
    }

    /// Whether the stream itself reported failure (a process can exit 0 and
    /// still have failed).
    pub fn reported_error(&self) -> bool {
        self.error.is_some()
    }

    fn rel(&self, path: &str) -> String {
        display_relative(
            &self.vault,
            self.canonical_vault.as_deref(),
            Path::new(path),
        )
    }

    fn claude_event(&mut self, event: &Value) -> Vec<String> {
        let mut lines = Vec::new();
        match event["type"].as_str().unwrap_or_default() {
            "system" if event["subtype"] == "init" => {
                lines.push(match event["model"].as_str() {
                    Some(model) => format!("Claude Code started ({model})"),
                    None => "Claude Code started".to_string(),
                });
            }
            "assistant" => {
                for block in event["message"]["content"].as_array().into_iter().flatten() {
                    match block["type"].as_str().unwrap_or_default() {
                        "text" => {
                            if let Some(text) = text_of(&block["text"]) {
                                lines.push(clip(text, MAX_PROGRESS_CHARS));
                            }
                        }
                        "tool_use" => {
                            let line = self.claude_tool(
                                block["name"].as_str().unwrap_or("tool"),
                                &block["input"],
                            );
                            self.activity.push(line.clone());
                            lines.push(line);
                        }
                        _ => {}
                    }
                }
            }
            "result" => {
                let failed = event["is_error"].as_bool().unwrap_or(false)
                    || event["subtype"]
                        .as_str()
                        .is_some_and(|subtype| subtype != "success");
                let result = text_of(&event["result"]).map(str::to_string);
                if failed {
                    let reason = result
                        .or_else(|| event["subtype"].as_str().map(|s| s.replace('_', " ")))
                        .unwrap_or_else(|| "the agent reported an error".to_string());
                    lines.push(format!("Failed: {}", clip(&reason, MAX_PROGRESS_CHARS)));
                    self.error = Some(reason);
                } else {
                    if let Some(result) = result {
                        self.summary = Some(result);
                    }
                    lines.push("Finished".to_string());
                }
            }
            _ => {}
        }
        lines
    }

    fn claude_tool(&self, name: &str, input: &Value) -> String {
        let path = || {
            input["file_path"]
                .as_str()
                .or_else(|| input["path"].as_str())
                .map(|p| self.rel(p))
        };
        let field = |key: &str| input[key].as_str().map(|v| clip(v, 120));
        let described = match name {
            "Write" => path().map(|p| format!("Writing {p}")),
            "Edit" | "MultiEdit" => path().map(|p| format!("Editing {p}")),
            "Read" => path().map(|p| format!("Reading {p}")),
            "Glob" => field("pattern").map(|p| format!("Looking for files: {p}")),
            "Grep" => field("pattern").map(|p| format!("Searching notes for \"{p}\"")),
            "WebFetch" => field("url").map(|u| format!("Fetching {u}")),
            "WebSearch" => field("query").map(|q| format!("Searching the web: {q}")),
            _ => None,
        };
        described.unwrap_or_else(|| format!("Using {name}"))
    }

    fn codex_event(&mut self, event: &Value) -> Vec<String> {
        let mut lines = Vec::new();
        let kind = event["type"].as_str().unwrap_or_default();
        match kind {
            "thread.started" => lines.push("Codex started".to_string()),
            "item.started" | "item.completed" => {
                let done = kind == "item.completed";
                let item = &event["item"];
                // Older builds call the field `item_type`.
                let item_type = item["type"]
                    .as_str()
                    .or_else(|| item["item_type"].as_str())
                    .unwrap_or_default();
                match item_type {
                    "agent_message" | "assistant_message" if done => {
                        if let Some(text) = text_of(&item["text"]) {
                            self.summary = Some(text.to_string());
                            lines.push(clip(text, MAX_PROGRESS_CHARS));
                        }
                    }
                    "command_execution" if !done => {
                        if let Some(command) = text_of(&item["command"]) {
                            let line = format!("Running {}", clip(command, 120));
                            self.activity.push(line.clone());
                            lines.push(line);
                        }
                    }
                    "file_change" if done => {
                        for change in item["changes"].as_array().into_iter().flatten() {
                            let Some(path) = change["path"].as_str() else {
                                continue;
                            };
                            let verb = match change["kind"].as_str().unwrap_or_default() {
                                "add" => "Writing",
                                "delete" => "Deleting",
                                _ => "Editing",
                            };
                            let line = format!("{verb} {}", self.rel(path));
                            self.activity.push(line.clone());
                            lines.push(line);
                        }
                    }
                    "web_search" if !done => {
                        let line = match text_of(&item["query"]) {
                            Some(query) => format!("Searching the web: {}", clip(query, 120)),
                            None => "Searching the web".to_string(),
                        };
                        self.activity.push(line.clone());
                        lines.push(line);
                    }
                    "error" => {
                        if let Some(message) = text_of(&item["message"]) {
                            // Error items are non-fatal; some are only warnings.
                            let label = match item["severity"].as_str() {
                                Some("warning") => "Warning",
                                _ => "Error",
                            };
                            lines.push(format!("{label}: {}", clip(message, MAX_PROGRESS_CHARS)));
                        }
                    }
                    _ => {}
                }
            }
            "turn.failed" | "error" => {
                let message = text_of(&event["error"]["message"])
                    .or_else(|| text_of(&event["message"]))
                    .unwrap_or("the agent reported an error")
                    .to_string();
                lines.push(format!("Failed: {}", clip(&message, MAX_PROGRESS_CHARS)));
                self.error = Some(message);
            }
            "turn.completed" => lines.push("Finished".to_string()),
            _ => {
                // The pre-1.0 protocol: {"id": "...", "msg": {"type": ...}}.
                let msg = &event["msg"];
                match msg["type"].as_str().unwrap_or_default() {
                    "agent_message" => {
                        if let Some(text) = text_of(&msg["message"]) {
                            self.summary = Some(text.to_string());
                            lines.push(clip(text, MAX_PROGRESS_CHARS));
                        }
                    }
                    "error" => {
                        if let Some(message) = text_of(&msg["message"]) {
                            lines.push(format!("Failed: {}", clip(message, MAX_PROGRESS_CHARS)));
                            self.error = Some(message.to_string());
                        }
                    }
                    _ => {}
                }
            }
        }
        lines
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn claude() -> StreamParser {
        StreamParser::new(AgentKind::Claude, Path::new("/Users/me/postgrad"))
    }

    fn codex() -> StreamParser {
        StreamParser::new(AgentKind::Codex, Path::new("/Users/me/postgrad"))
    }

    fn out(parser: &mut StreamParser, value: Value) -> Option<String> {
        parser.feed(Stream::Stdout, &value.to_string())
    }

    #[test]
    fn claude_progress_lines() {
        let mut p = claude();
        assert_eq!(
            out(
                &mut p,
                json!({"type":"system","subtype":"init","model":"claude-sonnet","tools":[]})
            )
            .unwrap(),
            "Claude Code started (claude-sonnet)"
        );
        let tool = |name: &str, input: Value| json!({"type":"assistant","message":{"content":[{"type":"tool_use","id":"t","name":name,"input":input}]}});
        assert_eq!(
            out(
                &mut p,
                tool(
                    "Write",
                    json!({"file_path":"/Users/me/postgrad/concepts/entropy.md","content":"x"})
                )
            )
            .unwrap(),
            "Writing concepts/entropy.md"
        );
        assert_eq!(
            out(
                &mut p,
                tool("Edit", json!({"file_path":"/Users/me/postgrad/inbox/a.md"}))
            )
            .unwrap(),
            "Editing inbox/a.md"
        );
        assert_eq!(
            out(&mut p, tool("Read", json!({"file_path":"/etc/hosts"}))).unwrap(),
            "Reading /etc/hosts"
        );
        assert_eq!(
            out(&mut p, tool("Glob", json!({"pattern":"concepts/*.md"}))).unwrap(),
            "Looking for files: concepts/*.md"
        );
        assert_eq!(
            out(&mut p, tool("Grep", json!({"pattern":"entropy"}))).unwrap(),
            "Searching notes for \"entropy\""
        );
        assert_eq!(
            out(&mut p, tool("WebFetch", json!({"url":"https://e.org/a"}))).unwrap(),
            "Fetching https://e.org/a"
        );
        assert_eq!(
            out(&mut p, tool("WebSearch", json!({"query":"shannon 1948"}))).unwrap(),
            "Searching the web: shannon 1948"
        );
        assert_eq!(
            out(&mut p, tool("TodoWrite", json!({}))).unwrap(),
            "Using TodoWrite"
        );
        // Text and tool use in one message; long text is clipped to one line.
        let long = format!("I will now\nwrite the note. {}", "x".repeat(500));
        let mixed = json!({"type":"assistant","message":{"content":[
            {"type":"text","text":long},
            {"type":"tool_use","name":"Write","input":{"file_path":"sources/a.md"}}]}});
        let text = out(&mut p, mixed).unwrap();
        let (first, second) = text.split_once('\n').unwrap();
        assert!(first.starts_with("I will now write the note. xxx") && first.ends_with('…'));
        assert_eq!(first.chars().count(), MAX_PROGRESS_CHARS);
        assert_eq!(second, "Writing sources/a.md");
        // Tool results and unknown events are silent.
        assert_eq!(
            out(
                &mut p,
                json!({"type":"user","message":{"content":[{"type":"tool_result","content":"ok"}]}})
            ),
            None
        );
        assert_eq!(out(&mut p, json!({"type":"stream_event"})), None);
        assert_eq!(p.summary(), None);
    }

    #[test]
    fn claude_result_is_the_summary() {
        let mut p = claude();
        out(
            &mut p,
            json!({"type":"assistant","message":{"content":[{"type":"text","text":"working"}]}}),
        );
        assert_eq!(
            out(&mut p, json!({"type":"result","subtype":"success","is_error":false,"result":"Added 2 concept notes.\nWrote 9 cards."})).unwrap(),
            "Finished"
        );
        assert_eq!(
            p.summary().unwrap(),
            "Added 2 concept notes.\nWrote 9 cards."
        );
        assert!(!p.reported_error());
        assert_eq!(p.error(), None);
    }

    #[test]
    fn claude_error_results() {
        let mut p = claude();
        let line = out(
            &mut p,
            json!({"type":"result","subtype":"error_max_turns","is_error":true}),
        )
        .unwrap();
        assert_eq!(line, "Failed: error max turns");
        assert!(p.reported_error());
        assert_eq!(p.error().unwrap(), "error max turns");

        let mut p = claude();
        out(
            &mut p,
            json!({"type":"result","subtype":"success","is_error":true,"result":"Invalid API key · Please run /login"}),
        );
        assert_eq!(p.error().unwrap(), "Invalid API key · Please run /login");
        assert_eq!(p.summary(), None);
    }

    #[test]
    fn codex_progress_and_summary() {
        let mut p = codex();
        assert_eq!(
            out(&mut p, json!({"type":"thread.started","thread_id":"t"})).unwrap(),
            "Codex started"
        );
        assert_eq!(out(&mut p, json!({"type":"turn.started"})), None);
        assert_eq!(
            out(&mut p, json!({"type":"item.started","item":{"id":"i1","type":"command_execution","command":"bash -lc 'ls concepts'","status":"in_progress"}})).unwrap(),
            "Running bash -lc 'ls concepts'"
        );
        assert_eq!(
            out(
                &mut p,
                json!({"type":"item.completed","item":{"id":"i1","type":"command_execution","command":"ls","exit_code":0}})
            ),
            None
        );
        assert_eq!(
            out(
                &mut p,
                json!({"type":"item.completed","item":{"id":"i2","type":"file_change","changes":[
                {"path":"/Users/me/postgrad/concepts/entropy.md","kind":"add"},
                {"path":"inbox/a.md","kind":"update"},
                {"path":"concepts/dup.md","kind":"delete"}]}})
            )
            .unwrap(),
            "Writing concepts/entropy.md\nEditing inbox/a.md\nDeleting concepts/dup.md"
        );
        assert_eq!(
            out(
                &mut p,
                json!({"type":"item.completed","item":{"id":"i3","type":"reasoning","text":"thinking"}})
            ),
            None
        );
        assert_eq!(
            out(&mut p, json!({"type":"item.started","item":{"id":"i4","type":"web_search","query":"entropy"}})).unwrap(),
            "Searching the web: entropy"
        );
        out(
            &mut p,
            json!({"type":"item.completed","item":{"id":"i5","type":"agent_message","text":"First message."}}),
        );
        assert_eq!(
            out(&mut p, json!({"type":"item.completed","item":{"id":"i6","type":"agent_message","text":"Added Entropy with 5 cards."}})).unwrap(),
            "Added Entropy with 5 cards."
        );
        assert_eq!(
            out(&mut p, json!({"type":"turn.completed","usage":{}})).unwrap(),
            "Finished"
        );
        assert_eq!(p.summary().unwrap(), "Added Entropy with 5 cards.");
        assert!(!p.reported_error());
    }

    #[test]
    fn codex_error_items_are_not_failures() {
        let mut p = codex();
        assert_eq!(
            out(&mut p, json!({"type":"item.completed","item":{"id":"item_0","type":"error","message":"model rerouted","severity":"warning"}})).unwrap(),
            "Warning: model rerouted"
        );
        assert_eq!(
            out(&mut p, json!({"type":"item.completed","item":{"id":"item_1","type":"error","message":"tool failed"}})).unwrap(),
            "Error: tool failed"
        );
        assert!(!p.reported_error());
    }

    /// The vault is reached through a symlink (as the macOS temp dir is) and
    /// the agent reports resolved paths.
    #[cfg(unix)]
    #[test]
    fn paths_are_vault_relative_through_a_symlink() {
        let dir = tempfile::tempdir().unwrap();
        let base = std::fs::canonicalize(dir.path()).unwrap();
        let real = base.join("real");
        std::fs::create_dir_all(real.join("concepts")).unwrap();
        let link = base.join("link");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let mut p = StreamParser::new(AgentKind::Claude, &link);
        let write = |path: &Path| json!({"type":"assistant","message":{"content":[{"type":"tool_use","name":"Write","input":{"file_path":path}}]}});
        assert_eq!(
            out(&mut p, write(&real.join("concepts/x.md"))).unwrap(),
            "Writing concepts/x.md"
        );
        assert_eq!(
            out(&mut p, write(&link.join("concepts/x.md"))).unwrap(),
            "Writing concepts/x.md"
        );
    }

    #[test]
    fn codex_failures_and_legacy_protocol() {
        let mut p = codex();
        assert_eq!(
            out(
                &mut p,
                json!({"type":"turn.failed","error":{"message":"stream disconnected"}})
            )
            .unwrap(),
            "Failed: stream disconnected"
        );
        assert_eq!(p.error().unwrap(), "stream disconnected");

        let mut p = codex();
        out(&mut p, json!({"type":"error","message":"not logged in"}));
        assert_eq!(p.error().unwrap(), "not logged in");

        let mut p = codex();
        out(
            &mut p,
            json!({"id":"0","msg":{"type":"agent_message","message":"Legacy summary."}}),
        );
        out(&mut p, json!({"id":"0","msg":{"type":"task_complete"}}));
        assert_eq!(p.summary().unwrap(), "Legacy summary.");
    }

    #[test]
    fn falls_back_to_last_plain_lines() {
        let mut p = claude();
        for i in 0..8 {
            assert_eq!(
                p.feed(Stream::Stdout, &format!("plain line {i}\n"))
                    .unwrap(),
                format!("plain line {i}")
            );
        }
        assert_eq!(p.feed(Stream::Stdout, "   "), None);
        assert_eq!(
            p.feed(Stream::Stdout, "{ broken json").unwrap(),
            "{ broken json"
        );
        let summary = p.summary().unwrap();
        assert_eq!(summary.lines().count(), TAIL_LINES);
        assert!(summary.ends_with("{ broken json"));
        assert!(summary.starts_with("plain line 4"));

        assert_eq!(
            p.feed(Stream::Stderr, "warning: something").unwrap(),
            "warning: something"
        );
        p.feed(Stream::Stderr, "Error: command not found: node");
        assert_eq!(
            p.error().unwrap(),
            "warning: something\nError: command not found: node"
        );
        // stderr noise alone is not a reported failure.
        assert!(!p.reported_error());
    }
}
