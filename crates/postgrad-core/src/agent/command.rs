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

const CLAUDE_TOOLS: [&str; 5] = ["Read", "Write", "Edit", "Glob", "Grep"];
const CLAUDE_WEB_TOOLS: [&str; 2] = ["WebFetch", "WebSearch"];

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
            args.extend([
                s("-p"),
                s(inv.prompt),
                s("--output-format"),
                s("stream-json"),
                s("--verbose"),
                s("--permission-mode"),
                s("acceptEdits"),
                s("--allowedTools"),
            ]);
            args.extend(CLAUDE_TOOLS.iter().map(|tool| s(tool)));
            if inv.web_access {
                args.extend(CLAUDE_WEB_TOOLS.iter().map(|tool| s(tool)));
            }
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

    // Node-based CLIs need `node` (usually next to them) on PATH.
    let mut path_dirs: Vec<PathBuf> = Vec::new();
    let binary_dir = inv.binary.parent().map(Path::to_path_buf);
    let inherited = inv
        .path_env
        .as_ref()
        .map(|path| std::env::split_paths(path).collect::<Vec<_>>())
        .unwrap_or_default();
    for dir in binary_dir
        .into_iter()
        .chain(common_bin_dirs(inv.home.as_deref()))
        .chain(inherited)
    {
        if !dir.as_os_str().is_empty() && !path_dirs.contains(&dir) {
            path_dirs.push(dir);
        }
    }
    let mut env = Vec::new();
    if let Ok(path) = std::env::join_paths(&path_dirs) {
        env.push((s("PATH"), path));
    }

    AgentCommand {
        program: inv.binary.to_path_buf(),
        args,
        cwd: inv.vault.to_path_buf(),
        env,
        env_remove: NESTED_SESSION_VARS.iter().map(|name| s(name)).collect(),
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
    }

    #[test]
    fn claude_without_web_access_omits_web_tools() {
        let command = build_command(&invocation(AgentKind::Claude, &[], false));
        assert!(!command.args.iter().any(|a| a.starts_with("Web")));
        assert_eq!(command.args.last().unwrap(), "Grep");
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
}
