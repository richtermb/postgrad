//! Vault directory layout, path helpers and file primitives.

use std::fs;
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use sha2::{Digest, Sha256};

use crate::error::{Error, Result};

pub const INBOX_DIR: &str = "inbox";
pub const SOURCES_DIR: &str = "sources";
pub const CONCEPTS_DIR: &str = "concepts";
pub const STATE_DIR: &str = ".postgrad";
/// The agent instruction files; both get the same content.
pub const CONVENTION_FILES: [&str; 2] = ["CLAUDE.md", "AGENTS.md"];

/// Bump when `templates/conventions.md` changes, so unedited copies in
/// existing vaults are upgraded.
pub const CONVENTIONS_VERSION: u32 = 1;
const CONVENTIONS_BODY: &str = include_str!("templates/conventions.md");
const MARKER_PREFIX: &str = "<!-- postgrad-conventions v";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Vault {
    root: PathBuf,
}

impl Vault {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// Creates the directory structure and installs the agent instruction
    /// files. Safe to call on every start.
    pub fn init(&self) -> Result<()> {
        for dir in [
            self.inbox_dir(),
            self.sources_dir(),
            self.concepts_dir(),
            self.runs_dir(),
        ] {
            fs::create_dir_all(dir)?;
        }
        for name in CONVENTION_FILES {
            install_conventions(&self.root.join(name))?;
        }
        Ok(())
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn inbox_dir(&self) -> PathBuf {
        self.root.join(INBOX_DIR)
    }

    pub fn sources_dir(&self) -> PathBuf {
        self.root.join(SOURCES_DIR)
    }

    pub fn concepts_dir(&self) -> PathBuf {
        self.root.join(CONCEPTS_DIR)
    }

    pub fn state_dir(&self) -> PathBuf {
        self.root.join(STATE_DIR)
    }

    pub fn runs_dir(&self) -> PathBuf {
        self.state_dir().join("runs")
    }

    pub fn settings_path(&self) -> PathBuf {
        self.state_dir().join("settings.json")
    }

    pub fn db_path(&self) -> PathBuf {
        self.state_dir().join("reviews.sqlite")
    }

    /// Note id for a file in the vault: the vault-relative path without the
    /// `.md` extension, with forward slashes.
    pub fn note_id(&self, path: &Path) -> Option<String> {
        let rel = path.strip_prefix(&self.root).ok()?;
        if !rel
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("md"))
        {
            return None;
        }
        let rel = rel.with_extension("");
        let mut parts = Vec::new();
        for component in rel.components() {
            match component {
                Component::Normal(part) => parts.push(part.to_str()?.to_string()),
                _ => return None,
            }
        }
        (!parts.is_empty()).then(|| parts.join("/"))
    }

    /// Path shown to humans and agents: relative to the vault when inside it.
    ///
    /// The vault and the path may each be spelled through a symlink (on macOS
    /// `/var` is a link to `/private/var`, and an agent reports the resolved
    /// form), so both spellings of both are compared.
    pub fn display_path(&self, path: &Path) -> String {
        let canonical_root = fs::canonicalize(&self.root).ok();
        display_relative(&self.root, canonical_root.as_deref(), path)
    }
}

/// `path` relative to `root` when it lies inside it, whichever of the two is
/// spelled through a symlink; otherwise `path` unchanged. Forward slashes.
/// `canonical_root` is `root` with symlinks resolved, when that is known.
pub(crate) fn display_relative(root: &Path, canonical_root: Option<&Path>, path: &Path) -> String {
    let roots = || std::iter::once(root).chain(canonical_root);
    let strip = |candidate: &Path| {
        roots().find_map(|root| candidate.strip_prefix(root).ok().map(Path::to_path_buf))
    };
    let rel = strip(path)
        .or_else(|| {
            // Only an absolute path can be inside the vault under another
            // spelling; a relative one is already relative to it.
            path.is_absolute()
                .then(|| resolve_existing_prefix(path))
                .flatten()
                .and_then(|resolved| strip(&resolved))
        })
        .unwrap_or_else(|| path.to_path_buf());
    rel.to_string_lossy().replace('\\', "/")
}

/// Resolves the symlinks in the longest part of `path` that exists, and
/// appends the rest unchanged: an agent announces a file before writing it.
fn resolve_existing_prefix(path: &Path) -> Option<PathBuf> {
    let mut rest: Vec<&std::ffi::OsStr> = Vec::new();
    let mut current = path;
    loop {
        if let Ok(resolved) = fs::canonicalize(current) {
            return Some(rest.iter().rev().fold(resolved, |acc, part| acc.join(part)));
        }
        rest.push(current.file_name()?);
        current = current.parent()?;
    }
}

fn conventions_hash(body: &str) -> String {
    let digest = Sha256::digest(body.trim().as_bytes());
    hex(&digest[..6])
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn conventions_text() -> String {
    format!(
        "{MARKER_PREFIX}{CONVENTIONS_VERSION} {} (managed by postgrad; edit freely and your version is kept) -->\n{CONVENTIONS_BODY}",
        conventions_hash(CONVENTIONS_BODY)
    )
}

/// Parses the marker line into `(version, body hash)`.
fn parse_marker(line: &str) -> Option<(u32, &str)> {
    let rest = line.trim().strip_prefix(MARKER_PREFIX)?;
    let mut words = rest.split_whitespace();
    let version = words.next()?.parse().ok()?;
    Some((version, words.next()?))
}

/// Writes the instruction file when it is missing, or when it is an older
/// version that the user has not touched. Never overwrites user edits.
fn install_conventions(path: &Path) -> Result<bool> {
    let write = match fs::read_to_string(path) {
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => true,
        Err(err) => return Err(err.into()),
        Ok(existing) => {
            let (first, rest) = existing.split_once('\n').unwrap_or((&existing, ""));
            match parse_marker(first) {
                Some((version, hash)) => {
                    version < CONVENTIONS_VERSION && conventions_hash(rest) == hash
                }
                None => false,
            }
        }
    };
    if write {
        atomic_write(path, conventions_text().as_bytes())?;
    }
    Ok(write)
}

static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Writes via a temp file in the same directory followed by a rename, so
/// readers (the agent, Obsidian, the UI) never see a half-written file.
pub fn atomic_write(path: &Path, contents: &[u8]) -> Result<()> {
    let dir = path
        .parent()
        .ok_or_else(|| Error::Invalid(format!("no parent directory: {}", path.display())))?;
    fs::create_dir_all(dir)?;
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let tmp = dir.join(format!(
        ".{name}.{}.{}.tmp",
        std::process::id(),
        TMP_COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    let result = (|| -> std::io::Result<()> {
        let mut file = fs::File::create(&tmp)?;
        file.write_all(contents)?;
        file.sync_all()?;
        fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    Ok(result?)
}

/// Lowercase, hyphen-separated file-name slug. Keeps Unicode letters and
/// digits, drops everything else.
pub fn slugify(text: &str) -> String {
    let mut slug = String::new();
    let mut pending_dash = false;
    for c in text.chars() {
        if c.is_alphanumeric() {
            if pending_dash && !slug.is_empty() {
                slug.push('-');
            }
            pending_dash = false;
            slug.extend(c.to_lowercase());
        } else if c != '\'' && c != '\u{2019}' {
            pending_dash = true;
        }
        if slug.len() >= 80 {
            break;
        }
    }
    if slug.is_empty() {
        "untitled".to_string()
    } else {
        slug
    }
}

pub fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .filter(|home| !home.is_empty())
        .map(PathBuf::from)
}

/// Expands a leading `~` against the given home directory.
pub fn expand_tilde(path: &str, home: Option<&Path>) -> PathBuf {
    let path = path.trim();
    match (path.strip_prefix('~'), home) {
        (Some(""), Some(home)) => home.to_path_buf(),
        (Some(rest), Some(home)) if rest.starts_with(['/', '\\']) => home.join(&rest[1..]),
        _ => PathBuf::from(path),
    }
}

/// `~/postgrad`
pub fn default_vault_path() -> PathBuf {
    home_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("postgrad")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn init_creates_layout_and_instruction_files() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::new(dir.path().join("v"));
        vault.init().unwrap();
        for sub in ["inbox", "sources", "concepts", ".postgrad/runs"] {
            assert!(vault.root().join(sub).is_dir(), "{sub}");
        }
        let claude = fs::read_to_string(vault.root().join("CLAUDE.md")).unwrap();
        let agents = fs::read_to_string(vault.root().join("AGENTS.md")).unwrap();
        assert_eq!(claude, agents);
        assert!(claude.starts_with("<!-- postgrad-conventions v1 "));
        assert!(claude.contains("## Flashcards"));
        // Idempotent.
        vault.init().unwrap();
        assert_eq!(
            fs::read_to_string(vault.root().join("CLAUDE.md")).unwrap(),
            claude
        );
    }

    #[test]
    fn user_edits_and_user_files_are_never_overwritten() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("CLAUDE.md");

        fs::write(&path, "my own instructions\n").unwrap();
        assert!(!install_conventions(&path).unwrap());
        assert_eq!(fs::read_to_string(&path).unwrap(), "my own instructions\n");

        // Current version, edited by the user: kept.
        let edited = conventions_text() + "\nextra rule\n";
        fs::write(&path, &edited).unwrap();
        assert!(!install_conventions(&path).unwrap());
        assert_eq!(fs::read_to_string(&path).unwrap(), edited);

        // Older version, edited by the user (hash mismatch): kept.
        let old_edited = format!(
            "{MARKER_PREFIX}0 {} -->\nold body, edited\n",
            conventions_hash("old body")
        );
        fs::write(&path, &old_edited).unwrap();
        assert!(!install_conventions(&path).unwrap());
        assert_eq!(fs::read_to_string(&path).unwrap(), old_edited);
    }

    #[test]
    fn untouched_older_version_is_upgraded() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("AGENTS.md");
        let old = format!(
            "{MARKER_PREFIX}0 {} -->\nold body\n",
            conventions_hash("old body\n")
        );
        fs::write(&path, old).unwrap();
        assert!(install_conventions(&path).unwrap());
        assert_eq!(fs::read_to_string(&path).unwrap(), conventions_text());
        // And the freshly written file is recognised as unedited + current.
        assert!(!install_conventions(&path).unwrap());
    }

    #[test]
    fn slugify_cases() {
        assert_eq!(slugify("Shannon Entropy"), "shannon-entropy");
        assert_eq!(
            slugify("  Bayes' theorem (statistics)!  "),
            "bayes-theorem-statistics"
        );
        assert_eq!(slugify("C++ / Rust: a comparison"), "c-rust-a-comparison");
        assert_eq!(slugify("Schrödinger équation"), "schrödinger-équation");
        assert_eq!(slugify("???"), "untitled");
        assert_eq!(slugify(""), "untitled");
        assert!(slugify(&"long word ".repeat(40)).len() <= 84);
        assert!(!slugify(&"ab ".repeat(60)).ends_with('-'));
    }

    #[test]
    fn note_ids_and_display_paths() {
        let vault = Vault::new("/v");
        assert_eq!(
            vault.note_id(Path::new("/v/concepts/entropy.md")).unwrap(),
            "concepts/entropy"
        );
        assert_eq!(vault.note_id(Path::new("/v/a/b/c.MD")).unwrap(), "a/b/c");
        assert!(vault.note_id(Path::new("/v/inbox/x.jpg")).is_none());
        assert!(vault.note_id(Path::new("/elsewhere/x.md")).is_none());
        assert_eq!(
            vault.display_path(Path::new("/v/concepts/x.md")),
            "concepts/x.md"
        );
        assert_eq!(vault.display_path(Path::new("/other/x.md")), "/other/x.md");
    }

    /// The macOS temp-dir case (`/var` -> `/private/var`), reproduced with a
    /// symlink: the vault is opened through one spelling and the agent
    /// reports paths in the other.
    #[cfg(unix)]
    #[test]
    fn display_paths_see_through_a_symlinked_vault() {
        let dir = tempfile::tempdir().unwrap();
        let base = fs::canonicalize(dir.path()).unwrap();
        let real = base.join("real-vault");
        fs::create_dir_all(real.join("concepts")).unwrap();
        fs::write(real.join("concepts/x.md"), "# X").unwrap();
        let link = base.join("link-vault");
        std::os::unix::fs::symlink(&real, &link).unwrap();

        // Vault given through the link; paths reported resolved.
        let vault = Vault::new(&link);
        assert_eq!(
            vault.display_path(&real.join("concepts/x.md")),
            "concepts/x.md"
        );
        assert_eq!(
            vault.display_path(&link.join("concepts/x.md")),
            "concepts/x.md"
        );
        // A file that does not exist yet (announced before it is written).
        assert_eq!(
            vault.display_path(&real.join("concepts/new/y.md")),
            "concepts/new/y.md"
        );
        // Vault given resolved; paths reported through the link.
        let vault = Vault::new(&real);
        assert_eq!(
            vault.display_path(&link.join("concepts/x.md")),
            "concepts/x.md"
        );
        assert_eq!(
            vault.display_path(&link.join("sources/not-yet.md")),
            "sources/not-yet.md"
        );
        // Outside the vault, and relative paths, are left alone.
        let outside = base.join("elsewhere.md");
        assert_eq!(
            vault.display_path(&outside),
            outside.to_string_lossy().as_ref()
        );
        assert_eq!(
            vault.display_path(Path::new("concepts/x.md")),
            "concepts/x.md"
        );
    }

    #[test]
    fn atomic_write_replaces_and_leaves_no_temp_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sub/file.txt");
        atomic_write(&path, b"one").unwrap();
        atomic_write(&path, b"two").unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "two");
        assert_eq!(fs::read_dir(dir.path().join("sub")).unwrap().count(), 1);
    }

    #[test]
    fn tilde_expansion() {
        let home = Path::new("/home/me");
        assert_eq!(
            expand_tilde("~/postgrad", Some(home)),
            Path::new("/home/me/postgrad")
        );
        assert_eq!(expand_tilde("~", Some(home)), home);
        assert_eq!(
            expand_tilde("/abs/path", Some(home)),
            Path::new("/abs/path")
        );
        assert_eq!(expand_tilde("~other/x", Some(home)), Path::new("~other/x"));
        assert_eq!(expand_tilde("~/x", None), Path::new("~/x"));
    }
}
