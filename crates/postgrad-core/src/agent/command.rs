//! Building the command line for an agent run. Pure, so it can be tested
//! without either CLI installed.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use super::detect::common_bin_dirs;
use super::AgentKind;

/// A fully specified child process.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentCommand {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    /// Variables to set in the child.
    pub env: Vec<(String, OsString)>,
    /// Variables to remove from the inherited environment.
    pub env_remove: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct AgentInvocation<'a> {
    pub kind: AgentKind,
    /// Resolved path of the CLI.
    pub binary: &'a Path,
    pub vault: &'a Path,
    pub prompt: &'a str,
    /// Screenshots to attach (used by Codex; Claude reads them from disk).
    pub images: &'a [PathBuf],
    pub web_access: bool,
    /// The parent's `PATH` and home directory.
    pub path_env: Option<OsString>,
    pub home: Option<PathBuf>,
}

/// The tools an agent that writes the vault gets. There is deliberately no
/// `Bash`: under `--permission-mode acceptEdits` Claude Code runs file
/// commands such as `rm` inside the working directory without asking,
/// whatever `--allowedTools` says, so a pattern like `Bash(mv:*)` does not
/// confine it. Notes are removed by marking them `trash: true` instead (see
/// `notes::sweep_trash`).
const CLAUDE_TOOLS: [&str; 5] = ["Read", "Write", "Edit", "Glob", "Grep"];
const CLAUDE_WEB_TOOLS: [&str; 2] = ["WebFetch", "WebSearch"];

/// The built-in tools a vault-writing Claude run has, web tools included
/// only with web access.
fn claude_write_tools(web_access: bool) -> Vec<&'static str> {
    let mut tools = CLAUDE_TOOLS.to_vec();
    if web_access {
        tools.extend(CLAUDE_WEB_TOOLS);
    }
    tools
}

/// Variables that make Claude Code believe it is nested inside another
/// session (relevant when the app is started from a terminal during
/// development).
const NESTED_SESSION_VARS: [&str; 2] = ["CLAUDECODE", "CLAUDE_CODE_ENTRYPOINT"];

pub fn build_command(inv: &AgentInvocation<'_>) -> AgentCommand {
    let s = |text: &str| text.to_string();
    let vault = inv.vault.to_string_lossy().into_owned();
    let mut args: Vec<String> = Vec::new();
    match inv.kind {
        AgentKind::Claude => {
            let tools = claude_write_tools(inv.web_access);
            args.extend([
                s("-p"),
                s(inv.prompt),
                s("--output-format"),
                s("stream-json"),
                s("--verbose"),
                s("--permission-mode"),
                s("acceptEdits"),
                // `--tools` limits which built-in tools exist at all (so
                // there is no Bash); `--allowedTools` lets those run without
                // a permission prompt.
                s("--tools"),
                tools.join(","),
                s("--allowedTools"),
            ]);
            args.extend(tools.iter().map(|tool| s(tool)));
        }
        AgentKind::Codex => {
            args.extend([
                s("exec"),
                s("--json"),
                s("--skip-git-repo-check"),
                s("--sandbox"),
                s("workspace-write"),
            ]);
            if inv.web_access {
                // The workspace-write sandbox has no network unless enabled.
                args.extend([s("-c"), s("sandbox_workspace_write.network_access=true")]);
            }
            args.extend([s("-C"), vault]);
            for image in inv.images {
                args.extend([s("-i"), image.to_string_lossy().into_owned()]);
            }
            // `-i` accepts several values; `--` keeps the prompt from being
            // read as another image path.
            args.extend([s("--"), s(inv.prompt)]);
        }
    }

    finish(
        inv.binary,
        inv.vault,
        args,
        inv.path_env.as_ref(),
        inv.home.as_deref(),
    )
}

/// What the agent of a chat turn may do to the vault.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChatAccess {
    /// The tutor: reads the notes, changes nothing.
    ReadOnly,
    /// The curator: reads and writes the notes, with the web tools when
    /// `web` is set.
    Write { web: bool },
}

/// One turn of a chat with the agent (a tutoring session or the graph
/// chat): one agent process that either opens the conversation or resumes
/// the CLI's own record of it.
#[derive(Debug, Clone)]
pub struct TutorInvocation<'a> {
    pub kind: AgentKind,
    pub access: ChatAccess,
    /// Resolved path of the CLI.
    pub binary: &'a Path,
    pub vault: &'a Path,
    /// The tutor's standing instructions.
    pub system_prompt: &'a str,
    /// What the user (or, for the opening turn, the app) says this turn.
    pub text: &'a str,
    /// The CLI's own id of the conversation (Claude Code's session id,
    /// Codex's thread id) once a turn has reported it; `None` opens a new
    /// conversation.
    pub resume: Option<&'a str>,
    /// The parent's `PATH` and home directory.
    pub path_env: Option<OsString>,
    pub home: Option<PathBuf>,
}

/// The only tools the tutor gets: it reads the vault and changes nothing.
const TUTOR_CLAUDE_TOOLS: [&str; 3] = ["Read", "Glob", "Grep"];

pub fn build_tutor_command(inv: &TutorInvocation<'_>) -> AgentCommand {
    let s = |text: &str| text.to_string();
    let mut args: Vec<String> = Vec::new();
    match inv.kind {
        AgentKind::Claude => {
            args.extend([
                s("-p"),
                s("--output-format"),
                s("stream-json"),
                s("--verbose"),
                s("--include-partial-messages"),
                // The system prompt goes with every turn: a resumed session
                // keeps its history, not the flags it was started with.
                s("--append-system-prompt"),
                s(inv.system_prompt),
            ]);
            let tools = match inv.access {
                // No permission mode that accepts edits is given.
                ChatAccess::ReadOnly => TUTOR_CLAUDE_TOOLS.to_vec(),
                ChatAccess::Write { web } => {
                    args.extend([s("--permission-mode"), s("acceptEdits")]);
                    claude_write_tools(web)
                }
            };
            // `--tools` limits which built-in tools exist at all;
            // `--allowedTools` lets those run without a permission prompt.
            args.extend([s("--tools"), tools.join(","), s("--allowedTools")]);
            args.extend(tools.iter().map(|tool| s(tool)));
            if let Some(session) = inv.resume {
                args.extend([s("--resume"), s(session)]);
            }
            // `--` ends the tool list and keeps an answer such as "-1" or
            // "--x" from being read as an option.
            args.extend([s("--"), s(inv.text)]);
        }
        AgentKind::Codex => {
            // These options belong to `codex exec` itself and so come before
            // the `resume` subcommand, which inherits them.
            args.extend([
                s("exec"),
                s("--json"),
                s("--skip-git-repo-check"),
                s("--sandbox"),
            ]);
            match inv.access {
                ChatAccess::ReadOnly => args.push(s("read-only")),
                ChatAccess::Write { web } => {
                    args.push(s("workspace-write"));
                    if web {
                        // The workspace-write sandbox has no network unless
                        // enabled.
                        args.extend([s("-c"), s("sandbox_workspace_write.network_access=true")]);
                    }
                }
            }
            args.extend([s("-C"), inv.vault.to_string_lossy().into_owned()]);
            match inv.resume {
                Some(thread) => args.extend([s("resume"), s(thread), s("--"), s(inv.text)]),
                // Codex has no system-prompt flag: the instructions open the
                // conversation and stay in the thread it resumes.
                None => args.extend([
                    s("--"),
                    format!("{}\n\n---\n\n{}", inv.system_prompt.trim_end(), inv.text),
                ]),
            }
        }
    }
    finish(
        inv.binary,
        inv.vault,
        args,
        inv.path_env.as_ref(),
        inv.home.as_deref(),
    )
}

/// Working directory and environment shared by every agent process.
fn finish(
    binary: &Path,
    vault: &Path,
    args: Vec<String>,
    path_env: Option<&OsString>,
    home: Option<&Path>,
) -> AgentCommand {
    // Node-based CLIs need `node` (usually next to them) on PATH.
    let mut path_dirs: Vec<PathBuf> = Vec::new();
    let binary_dir = binary.parent().map(Path::to_path_buf);
    let inherited = path_env
        .map(|path| std::env::split_paths(path).collect::<Vec<_>>())
        .unwrap_or_default();
    for dir in binary_dir
        .into_iter()
        .chain(common_bin_dirs(home))
        .chain(inherited)
    {
        if !dir.as_os_str().is_empty() && !path_dirs.contains(&dir) {
            path_dirs.push(dir);
        }
    }
    let mut env = Vec::new();
    if let Ok(path) = std::env::join_paths(&path_dirs) {
        env.push(("PATH".to_string(), path));
    }

    AgentCommand {
        program: binary.to_path_buf(),
        args,
        cwd: vault.to_path_buf(),
        env,
        env_remove: NESTED_SESSION_VARS
            .iter()
            .map(|name| name.to_string())
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn invocation<'a>(
        kind: AgentKind,
        images: &'a [PathBuf],
        web_access: bool,
    ) -> AgentInvocation<'a> {
        AgentInvocation {
            kind,
            binary: Path::new("/Users/me/.nvm/versions/node/v20.0.0/bin/tool"),
            vault: Path::new("/Users/me/postgrad"),
            prompt: "Do the thing\nwith two lines",
            images,
            web_access,
            path_env: Some(OsString::from("/usr/bin:/bin:/opt/homebrew/bin")),
            home: Some(PathBuf::from("/Users/me")),
        }
    }

    #[test]
    fn claude_command_line() {
        let command = build_command(&invocation(AgentKind::Claude, &[], true));
        assert_eq!(
            command.program,
            Path::new("/Users/me/.nvm/versions/node/v20.0.0/bin/tool")
        );
        assert_eq!(command.cwd, Path::new("/Users/me/postgrad"));
        assert_eq!(
            command.args,
            [
                "-p",
                "Do the thing\nwith two lines",
                "--output-format",
                "stream-json",
                "--verbose",
                "--permission-mode",
                "acceptEdits",
                "--tools",
                "Read,Write,Edit,Glob,Grep,WebFetch,WebSearch",
                "--allowedTools",
                "Read",
                "Write",
                "Edit",
                "Glob",
                "Grep",
                "WebFetch",
                "WebSearch"
            ]
        );
        assert!(command.env_remove.contains(&"CLAUDECODE".to_string()));
        // No shell: a note is removed by marking it, never by `rm`.
        assert!(!command.args.iter().any(|a| a.contains("Bash")));
    }

    #[test]
    fn claude_without_web_access_omits_web_tools() {
        let command = build_command(&invocation(AgentKind::Claude, &[], false));
        assert!(!command.args.iter().any(|a| a.starts_with("Web")));
        assert_eq!(command.args.last().unwrap(), "Grep");
        let pos = command.args.iter().position(|a| a == "--tools").unwrap();
        assert_eq!(command.args[pos + 1], "Read,Write,Edit,Glob,Grep");
    }

    #[test]
    fn codex_command_line() {
        let images = [
            PathBuf::from("/Users/me/postgrad/inbox/a.jpg"),
            PathBuf::from("/Users/me/postgrad/inbox/b.jpg"),
        ];
        let command = build_command(&invocation(AgentKind::Codex, &images, false));
        assert_eq!(
            command.args,
            [
                "exec",
                "--json",
                "--skip-git-repo-check",
                "--sandbox",
                "workspace-write",
                "-C",
                "/Users/me/postgrad",
                "-i",
                "/Users/me/postgrad/inbox/a.jpg",
                "-i",
                "/Users/me/postgrad/inbox/b.jpg",
                "--",
                "Do the thing\nwith two lines"
            ]
        );
        assert_eq!(command.cwd, Path::new("/Users/me/postgrad"));

        let with_web = build_command(&invocation(AgentKind::Codex, &[], true));
        let pos = with_web.args.iter().position(|a| a == "-c").unwrap();
        assert_eq!(
            with_web.args[pos + 1],
            "sandbox_workspace_write.network_access=true"
        );
        assert!(!with_web.args.contains(&"-i".to_string()));
        assert_eq!(
            with_web.args.last().unwrap(),
            "Do the thing\nwith two lines"
        );
    }

    #[test]
    fn child_path_starts_with_binary_dir_then_common_dirs_then_inherited() {
        let command = build_command(&invocation(AgentKind::Claude, &[], true));
        let (name, value) = &command.env[0];
        assert_eq!(name, "PATH");
        let dirs: Vec<PathBuf> = std::env::split_paths(value).collect();
        assert_eq!(
            dirs[0],
            Path::new("/Users/me/.nvm/versions/node/v20.0.0/bin")
        );
        let pos = |dir: &str| {
            dirs.iter()
                .position(|d| d == Path::new(dir))
                .unwrap_or_else(|| panic!("{dir} missing"))
        };
        assert!(pos("/Users/me/.local/bin") < pos("/usr/bin"));
        assert!(pos("/opt/homebrew/bin") < pos("/usr/bin"));
        assert!(pos("/usr/bin") < pos("/bin"));
        // No duplicates even though homebrew is both common and inherited.
        assert_eq!(
            dirs.iter()
                .filter(|d| d.as_path() == Path::new("/opt/homebrew/bin"))
                .count(),
            1
        );
    }

    fn tutor<'a>(kind: AgentKind, text: &'a str, resume: Option<&'a str>) -> TutorInvocation<'a> {
        TutorInvocation {
            kind,
            access: ChatAccess::ReadOnly,
            binary: Path::new("/opt/homebrew/bin/tool"),
            vault: Path::new("/Users/me/postgrad"),
            system_prompt: "You are a tutor.\n",
            text,
            resume,
            path_env: Some(OsString::from("/usr/bin:/bin")),
            home: Some(PathBuf::from("/Users/me")),
        }
    }

    #[test]
    fn claude_tutor_first_turn_is_read_only() {
        let command = build_tutor_command(&tutor(AgentKind::Claude, "Begin the session.", None));
        assert_eq!(
            command.args,
            [
                "-p",
                "--output-format",
                "stream-json",
                "--verbose",
                "--include-partial-messages",
                "--append-system-prompt",
                "You are a tutor.\n",
                "--tools",
                "Read,Glob,Grep",
                "--allowedTools",
                "Read",
                "Glob",
                "Grep",
                "--",
                "Begin the session."
            ]
        );
        assert_eq!(command.cwd, Path::new("/Users/me/postgrad"));
        for forbidden in ["Write", "Edit", "Bash", "--permission-mode", "acceptEdits"] {
            assert!(!command.args.iter().any(|a| a == forbidden), "{forbidden}");
        }
        assert!(command.env_remove.contains(&"CLAUDECODE".to_string()));
        assert_eq!(command.env[0].0, "PATH");
    }

    #[test]
    fn claude_tutor_later_turns_resume_the_session_and_keep_the_prompt() {
        let command = build_tutor_command(&tutor(AgentKind::Claude, "-1", Some("sess-1")));
        let pos = command.args.iter().position(|a| a == "--resume").unwrap();
        assert_eq!(command.args[pos + 1], "sess-1");
        assert!(command.args.contains(&"--append-system-prompt".to_string()));
        // The user's text is the last argument, after `--`, even when it
        // looks like an option.
        let n = command.args.len();
        assert_eq!(command.args[n - 2..], ["--", "-1"]);
        assert!(pos < n - 2);
    }

    #[test]
    fn codex_tutor_first_turn_carries_the_instructions() {
        let command = build_tutor_command(&tutor(AgentKind::Codex, "Begin the session.", None));
        assert_eq!(
            command.args,
            [
                "exec",
                "--json",
                "--skip-git-repo-check",
                "--sandbox",
                "read-only",
                "-C",
                "/Users/me/postgrad",
                "--",
                "You are a tutor.\n\n---\n\nBegin the session."
            ]
        );
    }

    #[test]
    fn codex_tutor_later_turns_resume_the_thread() {
        let command = build_tutor_command(&tutor(AgentKind::Codex, "--help", Some("thread-9")));
        assert_eq!(
            command.args,
            [
                "exec",
                "--json",
                "--skip-git-repo-check",
                "--sandbox",
                "read-only",
                "-C",
                "/Users/me/postgrad",
                "resume",
                "thread-9",
                "--",
                "--help"
            ]
        );
    }

    fn curator<'a>(
        kind: AgentKind,
        web: bool,
        text: &'a str,
        resume: Option<&'a str>,
    ) -> TutorInvocation<'a> {
        TutorInvocation {
            access: ChatAccess::Write { web },
            system_prompt: "You are the librarian.\n",
            ..tutor(kind, text, resume)
        }
    }

    #[test]
    fn claude_curator_first_turn_writes_the_vault_without_a_shell() {
        let command =
            build_tutor_command(&curator(AgentKind::Claude, false, "merge A into B", None));
        assert_eq!(
            command.args,
            [
                "-p",
                "--output-format",
                "stream-json",
                "--verbose",
                "--include-partial-messages",
                "--append-system-prompt",
                "You are the librarian.\n",
                "--permission-mode",
                "acceptEdits",
                "--tools",
                "Read,Write,Edit,Glob,Grep",
                "--allowedTools",
                "Read",
                "Write",
                "Edit",
                "Glob",
                "Grep",
                "--",
                "merge A into B"
            ]
        );
        assert_eq!(command.cwd, Path::new("/Users/me/postgrad"));
        for forbidden in ["Bash", "Web", "bypassPermissions", "--dangerously"] {
            assert!(
                !command.args.iter().any(|a| a.contains(forbidden)),
                "{forbidden}"
            );
        }
    }

    #[test]
    fn claude_curator_gets_web_tools_only_with_web_access_and_resumes() {
        let command = build_tutor_command(&curator(
            AgentKind::Claude,
            true,
            "--retag these",
            Some("sess-7"),
        ));
        let pos = command.args.iter().position(|a| a == "--tools").unwrap();
        assert_eq!(
            command.args[pos + 1..pos + 10],
            [
                "Read,Write,Edit,Glob,Grep,WebFetch,WebSearch",
                "--allowedTools",
                "Read",
                "Write",
                "Edit",
                "Glob",
                "Grep",
                "WebFetch",
                "WebSearch"
            ]
        );
        let n = command.args.len();
        assert_eq!(
            command.args[n - 4..],
            ["--resume", "sess-7", "--", "--retag these"]
        );
        assert!(command.args.contains(&"acceptEdits".to_string()));
        assert!(command.args.contains(&"--append-system-prompt".to_string()));
        assert!(!command.args.iter().any(|a| a.contains("Bash")));
    }

    #[test]
    fn codex_curator_runs_in_the_workspace_write_sandbox() {
        let first = build_tutor_command(&curator(AgentKind::Codex, false, "merge A into B", None));
        assert_eq!(
            first.args,
            [
                "exec",
                "--json",
                "--skip-git-repo-check",
                "--sandbox",
                "workspace-write",
                "-C",
                "/Users/me/postgrad",
                "--",
                "You are the librarian.\n\n---\n\nmerge A into B"
            ]
        );
        let later = build_tutor_command(&curator(
            AgentKind::Codex,
            true,
            "and delete C",
            Some("thread-3"),
        ));
        assert_eq!(
            later.args,
            [
                "exec",
                "--json",
                "--skip-git-repo-check",
                "--sandbox",
                "workspace-write",
                "-c",
                "sandbox_workspace_write.network_access=true",
                "-C",
                "/Users/me/postgrad",
                "resume",
                "thread-3",
                "--",
                "and delete C"
            ]
        );
    }
}
