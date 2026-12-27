//! Finding the `claude` and `codex` executables.
//!
//! GUI apps on macOS start with a minimal `PATH` (`/usr/bin:/bin:...`), so
//! besides `PATH` we look in the places these CLIs are usually installed.

use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::AgentKind;
use crate::settings::AgentPreference;
use crate::vault::home_dir;

/// Absolute paths of the agent CLIs that were found.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DetectedAgents {
    pub claude: Option<String>,
    pub codex: Option<String>,
}

impl DetectedAgents {
    pub fn path(&self, kind: AgentKind) -> Option<&str> {
        match kind {
            AgentKind::Claude => self.claude.as_deref(),
            AgentKind::Codex => self.codex.as_deref(),
        }
    }
}

/// Common install locations, most specific first.
pub fn common_bin_dirs(home: Option<&Path>) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(home) = home {
        for rel in [".claude/local", ".local/bin", ".bun/bin", ".npm-global/bin"] {
            dirs.push(home.join(rel));
        }
    }
    dirs.push(PathBuf::from("/opt/homebrew/bin"));
    dirs.push(PathBuf::from("/usr/local/bin"));
    if let Some(home) = home {
        dirs.push(home.join(".volta/bin"));
        dirs.push(home.join(".cargo/bin"));
        // nvm keeps one bin dir per installed Node version; newest first.
        let mut versions: Vec<PathBuf> = fs::read_dir(home.join(".nvm/versions/node"))
            .into_iter()
            .flatten()
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.path().join("bin"))
            .filter(|bin| bin.is_dir())
            .collect();
        versions.sort_by_key(|path| std::cmp::Reverse(version_key(path)));
        dirs.extend(versions);
    }
    dirs
}

/// `~/.nvm/versions/node/v20.11.1/bin` -> `[20, 11, 1]`
fn version_key(bin_dir: &Path) -> Vec<u64> {
    bin_dir
        .parent()
        .and_then(|dir| dir.file_name())
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
        .trim_start_matches('v')
        .split('.')
        .map(|part| part.parse().unwrap_or(0))
        .collect()
}

/// `PATH` entries followed by the common install locations, without
/// duplicates.
pub fn search_dirs(path_env: Option<&OsStr>, home: Option<&Path>) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    let from_path = path_env
        .map(|path| std::env::split_paths(path).collect::<Vec<_>>())
        .unwrap_or_default();
    for dir in from_path.into_iter().chain(common_bin_dirs(home)) {
        if !dir.as_os_str().is_empty() && !dirs.contains(&dir) {
            dirs.push(dir);
        }
    }
    dirs
}

fn is_executable(path: &Path) -> bool {
    let Ok(meta) = fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

pub fn find_binary(name: &str, dirs: &[PathBuf]) -> Option<PathBuf> {
    dirs.iter()
        .map(|dir| dir.join(name))
        .find(|candidate| is_executable(candidate))
}

/// Detection against an explicit `PATH` and home directory.
pub fn detect_agents_in(path_env: Option<&OsStr>, home: Option<&Path>) -> DetectedAgents {
    let dirs = search_dirs(path_env, home);
    let find = |kind: AgentKind| {
        find_binary(kind.binary_name(), &dirs).map(|path| path.to_string_lossy().into_owned())
    };
    DetectedAgents {
        claude: find(AgentKind::Claude),
        codex: find(AgentKind::Codex),
    }
}

/// Detection against the process environment.
pub fn detect_agents() -> DetectedAgents {
    detect_agents_in(std::env::var_os("PATH").as_deref(), home_dir().as_deref())
}

/// Applies the user's preference. `auto` prefers Claude Code, then Codex. An
/// explicit choice is never silently replaced by the other agent.
pub fn choose_agent(
    preference: AgentPreference,
    detected: &DetectedAgents,
) -> Option<(AgentKind, PathBuf)> {
    let pick = |kind: AgentKind| detected.path(kind).map(|path| (kind, PathBuf::from(path)));
    match preference {
        AgentPreference::Auto => pick(AgentKind::Claude).or_else(|| pick(AgentKind::Codex)),
        AgentPreference::Claude => pick(AgentKind::Claude),
        AgentPreference::Codex => pick(AgentKind::Codex),
    }
}

#[cfg(test)]
pub(crate) fn make_executable(path: &Path, contents: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, contents).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsString;

    #[test]
    fn finds_binaries_on_path_and_in_common_dirs() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        let on_path = dir.path().join("bin");
        make_executable(&on_path.join("codex"), "#!/bin/sh\n");
        make_executable(&home.join(".claude/local/claude"), "#!/bin/sh\n");
        let detected = detect_agents_in(Some(on_path.as_os_str()), Some(&home));
        assert_eq!(
            detected.claude.as_deref(),
            home.join(".claude/local/claude").to_str()
        );
        assert_eq!(detected.codex.as_deref(), on_path.join("codex").to_str());
        assert_eq!(detected.path(AgentKind::Codex), detected.codex.as_deref());
    }

    #[test]
    fn nothing_found_and_non_executables_are_ignored() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        fs::create_dir_all(home.join(".local/bin/claude")).unwrap(); // a directory
        fs::create_dir_all(home.join(".bun/bin")).unwrap();
        fs::write(home.join(".bun/bin/codex"), "not executable").unwrap();
        let empty = OsString::new();
        let dirs = search_dirs(Some(&empty), Some(&home));
        assert_eq!(find_binary("claude", &dirs), None);
        #[cfg(unix)]
        assert_eq!(find_binary("codex", &dirs), None);
    }

    #[test]
    fn path_takes_precedence_and_nvm_prefers_newest() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        for version in ["v18.19.0", "v20.11.1", "v9.0.0"] {
            make_executable(
                &home
                    .join(".nvm/versions/node")
                    .join(version)
                    .join("bin/claude"),
                "#!/bin/sh\n",
            );
        }
        let detected = detect_agents_in(None, Some(&home));
        assert!(detected.claude.unwrap().contains("v20.11.1"));

        let on_path = dir.path().join("first");
        make_executable(&on_path.join("claude"), "#!/bin/sh\n");
        let detected = detect_agents_in(Some(on_path.as_os_str()), Some(&home));
        assert_eq!(detected.claude.as_deref(), on_path.join("claude").to_str());
    }

    #[test]
    fn search_dirs_cover_the_usual_places_without_duplicates() {
        let home = Path::new("/Users/me");
        let path = OsString::from("/usr/bin:/opt/homebrew/bin:/bin");
        let dirs = search_dirs(Some(&path), Some(home));
        for expected in [
            "/usr/bin",
            "/Users/me/.claude/local",
            "/Users/me/.local/bin",
            "/Users/me/.bun/bin",
            "/Users/me/.npm-global/bin",
            "/opt/homebrew/bin",
            "/usr/local/bin",
            "/Users/me/.volta/bin",
            "/Users/me/.cargo/bin",
        ] {
            assert_eq!(
                dirs.iter()
                    .filter(|d| d.as_path() == Path::new(expected))
                    .count(),
                1,
                "{expected}"
            );
        }
        assert_eq!(dirs[0], Path::new("/usr/bin"));
    }

    #[test]
    fn preference_rules() {
        let both = DetectedAgents {
            claude: Some("/a/claude".into()),
            codex: Some("/b/codex".into()),
        };
        let only_codex = DetectedAgents {
            claude: None,
            codex: Some("/b/codex".into()),
        };
        let none = DetectedAgents::default();
        assert_eq!(
            choose_agent(AgentPreference::Auto, &both).unwrap().0,
            AgentKind::Claude
        );
        assert_eq!(
            choose_agent(AgentPreference::Auto, &only_codex).unwrap(),
            (AgentKind::Codex, PathBuf::from("/b/codex"))
        );
        assert_eq!(
            choose_agent(AgentPreference::Codex, &both).unwrap().0,
            AgentKind::Codex
        );
        assert_eq!(choose_agent(AgentPreference::Claude, &only_codex), None);
        assert_eq!(choose_agent(AgentPreference::Auto, &none), None);
    }
}
