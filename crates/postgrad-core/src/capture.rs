//! The capture inbox: one Markdown file plus one screenshot per capture.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use chrono::{DateTime, SecondsFormat, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::error::{Error, Result};
use crate::frontmatter;
use crate::notes::VaultIndex;
use crate::vault::{atomic_write, Vault};

/// A repeat capture of the same page within this window returns the existing
/// pending capture instead of creating a new one.
pub const DEDUP_WINDOW_SECS: i64 = 60;

const FIELD_ORDER: [&str; 10] = [
    "id",
    "captured_at",
    "app",
    "title",
    "url",
    "document_path",
    "screenshot",
    "status",
    "error",
    "notes",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CaptureStatus {
    Pending,
    Processing,
    Processed,
    Failed,
}

impl CaptureStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Processing => "processing",
            Self::Processed => "processed",
            Self::Failed => "failed",
        }
    }

    /// Lenient: the agent edits this field by hand.
    fn parse(text: &str) -> Option<Self> {
        match text.trim().to_ascii_lowercase().as_str() {
            "pending" => Some(Self::Pending),
            "processing" => Some(Self::Processing),
            "processed" | "done" | "complete" | "completed" => Some(Self::Processed),
            "failed" | "error" | "skipped" => Some(Self::Failed),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Capture {
    pub id: String,
    /// RFC 3339, UTC.
    pub captured_at: String,
    /// The window title at first; the agent replaces it with a title of
    /// what was captured. Empty when neither is known.
    pub title: String,
    pub app: String,
    pub url: Option<String>,
    pub document_path: Option<String>,
    /// Absolute path of the screenshot, when one exists on disk.
    pub screenshot_path: Option<String>,
    /// Length of the captured accessibility text.
    pub chars: usize,
    pub status: CaptureStatus,
    pub error: Option<String>,
    /// Ids of the vault notes the agent wrote or extended for this capture
    /// (frontmatter `notes`). As read from the file these are whatever the
    /// agent wrote; [`resolve_notes`] makes them canonical ids of notes that
    /// exist.
    #[serde(default)]
    pub notes: Vec<String>,
}

/// Replaces the `notes` of each capture by the canonical ids of the notes
/// they refer to, in order and without repeats, dropping references to notes
/// that do not exist.
pub fn resolve_notes(captures: &mut [Capture], index: &VaultIndex) {
    for capture in captures {
        let mut ids: Vec<String> = Vec::new();
        for reference in &capture.notes {
            if let Some(note) = index.find(reference) {
                if !ids.contains(&note.id) {
                    ids.push(note.id.clone());
                }
            }
        }
        capture.notes = ids;
    }
}

/// Rewrites the `notes` list in the frontmatter of every capture so that
/// each entry that refers to a note is that note's canonical id (the agent
/// writes the list by hand, and notes get renamed). Entries that match no
/// note are kept as they are. Returns the ids of the captures changed.
pub fn canonicalize_notes(vault: &Vault, index: &VaultIndex) -> Result<Vec<String>> {
    let entries = match fs::read_dir(vault.inbox_dir()) {
        Ok(entries) => entries,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(err.into()),
    };
    let mut paths: Vec<PathBuf> = entries
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "md"))
        .collect();
    paths.sort();
    let mut changed = Vec::new();
    for path in paths {
        let Some(id) = path.file_stem().and_then(|stem| stem.to_str()) else {
            continue;
        };
        if validate_id(id).is_err() {
            continue;
        }
        let Ok(raw) = fs::read_to_string(&path) else {
            continue;
        };
        let mut doc = frontmatter::parse(&raw);
        let written = frontmatter::get_list(&doc.frontmatter, "notes");
        let mut canonical: Vec<String> = Vec::new();
        for reference in &written {
            let id = match index.find(reference) {
                Some(note) => note.id.clone(),
                None => reference.clone(),
            };
            if !canonical.contains(&id) {
                canonical.push(id);
            }
        }
        if canonical == written {
            continue;
        }
        doc.frontmatter.insert(
            "notes".into(),
            Value::Array(canonical.into_iter().map(Value::String).collect()),
        );
        atomic_write(
            &path,
            frontmatter::render(&doc.frontmatter, &FIELD_ORDER, doc.body.trim()).as_bytes(),
        )?;
        changed.push(id.to_string());
    }
    Ok(changed)
}

/// What the capture layer hands over when the user shakes the mouse.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct NewCapture {
    pub app: String,
    pub title: String,
    pub url: Option<String>,
    pub document_path: Option<String>,
    /// Accessibility / OCR text of the window, if any.
    pub text: Option<String>,
    /// A temp file that is moved into the vault.
    pub screenshot_path: Option<PathBuf>,
    /// Encoded image bytes (JPEG unless they sniff as PNG or WebP). Ignored
    /// when `screenshot_path` is set.
    pub screenshot_bytes: Option<Vec<u8>>,
}

pub fn validate_id(id: &str) -> Result<()> {
    let ok = !id.is_empty()
        && id.len() <= 64
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    if ok {
        Ok(())
    } else {
        Err(Error::Invalid(format!("bad id: {id:?}")))
    }
}

static ID_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Unique id that sorts chronologically: UTC timestamp, microseconds, and a
/// process-wide sequence number to order ids created in the same instant.
pub(crate) fn new_id(now: DateTime<Utc>) -> String {
    let seq = ID_COUNTER.fetch_add(1, Ordering::Relaxed) % 10_000;
    format!(
        "{}-{:06}{:04}",
        now.format("%Y%m%dT%H%M%S"),
        now.timestamp_subsec_micros().min(999_999),
        seq
    )
}

fn md_path(vault: &Vault, id: &str) -> PathBuf {
    vault.inbox_dir().join(format!("{id}.md"))
}

fn none_if_blank(value: Option<String>) -> Option<String> {
    value
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

fn sniff_extension(bytes: &[u8]) -> &'static str {
    if bytes.starts_with(b"\x89PNG") {
        "png"
    } else if bytes.len() > 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        "webp"
    } else {
        "jpg"
    }
}

fn move_file(from: &Path, to: &Path) -> std::io::Result<()> {
    if fs::rename(from, to).is_ok() {
        return Ok(());
    }
    // Different filesystem (temp dir vs vault): copy, then remove.
    fs::copy(from, to)?;
    let _ = fs::remove_file(from);
    Ok(())
}

fn same_page(existing: &Capture, new: &NewCapture, url: &Option<String>) -> bool {
    match (&existing.url, url) {
        (Some(a), Some(b)) => a == b,
        (None, None) => existing.app == new.app.trim() && existing.title == new.title.trim(),
        _ => false,
    }
}

/// Adds a capture to the inbox. Returns the capture and whether it was newly
/// created (`false` when an identical recent pending capture was reused).
pub fn add(vault: &Vault, new: NewCapture, now: DateTime<Utc>) -> Result<(Capture, bool)> {
    let url = none_if_blank(new.url.clone());
    if let Some(latest) = list(vault)?
        .into_iter()
        .find(|c| c.status == CaptureStatus::Pending)
    {
        let age = DateTime::parse_from_rfc3339(&latest.captured_at)
            .map(|at| (now - at.with_timezone(&Utc)).num_seconds())
            .unwrap_or(i64::MAX);
        if (0..=DEDUP_WINDOW_SECS).contains(&age) && same_page(&latest, &new, &url) {
            if let Some(tmp) = &new.screenshot_path {
                let _ = fs::remove_file(tmp);
            }
            return Ok((latest, false));
        }
    }

    fs::create_dir_all(vault.inbox_dir())?;
    let mut id = new_id(now);
    while md_path(vault, &id).exists() {
        id = new_id(now);
    }
    let screenshot = if let Some(src) = &new.screenshot_path {
        let ext = src
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase)
            .filter(|e| matches!(e.as_str(), "png" | "webp" | "jpg"))
            .unwrap_or_else(|| "jpg".to_string());
        let name = format!("{id}.{ext}");
        move_file(src, &vault.inbox_dir().join(&name))?;
        Some(name)
    } else if let Some(bytes) = new.screenshot_bytes.as_deref().filter(|b| !b.is_empty()) {
        let name = format!("{id}.{}", sniff_extension(bytes));
        atomic_write(&vault.inbox_dir().join(&name), bytes)?;
        Some(name)
    } else {
        None
    };

    let opt = |value: Option<String>| value.map(Value::String).unwrap_or(Value::Null);
    let mut fm = Map::new();
    fm.insert("id".into(), Value::String(id.clone()));
    fm.insert(
        "captured_at".into(),
        Value::String(now.to_rfc3339_opts(SecondsFormat::Secs, true)),
    );
    fm.insert("app".into(), Value::String(new.app.trim().to_string()));
    fm.insert("title".into(), Value::String(new.title.trim().to_string()));
    fm.insert("url".into(), opt(url));
    fm.insert(
        "document_path".into(),
        opt(none_if_blank(new.document_path)),
    );
    fm.insert("screenshot".into(), opt(screenshot));
    fm.insert("status".into(), Value::String("pending".into()));
    fm.insert("error".into(), Value::Null);
    let body = new.text.unwrap_or_default();
    atomic_write(
        &md_path(vault, &id),
        frontmatter::render(&fm, &FIELD_ORDER, body.trim()).as_bytes(),
    )?;
    Ok((get(vault, &id)?, true))
}

fn read(vault: &Vault, path: &Path) -> Option<Capture> {
    let stem = path.file_stem()?.to_str()?.to_string();
    validate_id(&stem).ok()?;
    let doc = frontmatter::parse(&fs::read_to_string(path).ok()?);
    let fm = &doc.frontmatter;
    let text = |key: &str| frontmatter::get_string(fm, key);
    // The file name is the identity; an agent cannot rename a capture by
    // editing its frontmatter.
    let captured_at = text("captured_at")
        .filter(|at| DateTime::parse_from_rfc3339(at).is_ok())
        .or_else(|| {
            let modified: DateTime<Utc> = fs::metadata(path).ok()?.modified().ok()?.into();
            Some(modified.to_rfc3339_opts(SecondsFormat::Secs, true))
        })?;
    let screenshot_path = text("screenshot")
        .filter(|name| !name.contains(['/', '\\']) && !name.starts_with('.'))
        .map(|name| vault.inbox_dir().join(name))
        .filter(|p| p.is_file())
        .map(|p| p.to_string_lossy().into_owned());
    let error = text("error").filter(|e| e != "null");
    // An unknown status with an error is a failure; otherwise leave it for
    // the orchestrator to sort out as still-pending.
    let status = text("status")
        .and_then(|s| CaptureStatus::parse(&s))
        .unwrap_or(if error.is_some() {
            CaptureStatus::Failed
        } else {
            CaptureStatus::Pending
        });
    Some(Capture {
        id: stem,
        captured_at,
        title: text("title").unwrap_or_default(),
        app: text("app").unwrap_or_default(),
        url: text("url"),
        document_path: text("document_path"),
        screenshot_path,
        chars: doc.body.trim().chars().count(),
        status,
        error: if status == CaptureStatus::Failed {
            error
        } else {
            None
        },
        notes: frontmatter::get_list(fm, "notes"),
    })
}

pub fn get(vault: &Vault, id: &str) -> Result<Capture> {
    validate_id(id)?;
    read(vault, &md_path(vault, id)).ok_or_else(|| Error::NotFound(format!("capture {id}")))
}

/// The accessibility text stored with a capture.
pub fn text(vault: &Vault, id: &str) -> Result<String> {
    validate_id(id)?;
    let raw = fs::read_to_string(md_path(vault, id))
        .map_err(|_| Error::NotFound(format!("capture {id}")))?;
    Ok(frontmatter::parse(&raw).body)
}

/// All captures, newest first.
pub fn list(vault: &Vault) -> Result<Vec<Capture>> {
    let entries = match fs::read_dir(vault.inbox_dir()) {
        Ok(entries) => entries,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(err.into()),
    };
    let mut captures: Vec<Capture> = entries
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "md"))
        .filter_map(|path| read(vault, &path))
        .collect();
    captures.sort_by(|a, b| {
        let key = |c: &Capture| DateTime::parse_from_rfc3339(&c.captured_at).ok();
        key(b).cmp(&key(a)).then_with(|| b.id.cmp(&a.id))
    });
    Ok(captures)
}

/// Sets the status (and error) of a capture, leaving the rest of the file as
/// it is.
pub fn set_status(
    vault: &Vault,
    id: &str,
    status: CaptureStatus,
    error: Option<&str>,
) -> Result<Capture> {
    validate_id(id)?;
    let path = md_path(vault, id);
    let raw = fs::read_to_string(&path).map_err(|_| Error::NotFound(format!("capture {id}")))?;
    let mut doc = frontmatter::parse(&raw);
    doc.frontmatter
        .insert("status".into(), Value::String(status.as_str().into()));
    let error = error.map(|e| e.split_whitespace().collect::<Vec<_>>().join(" "));
    doc.frontmatter.insert(
        "error".into(),
        error.map(Value::String).unwrap_or(Value::Null),
    );
    atomic_write(
        &path,
        frontmatter::render(&doc.frontmatter, &FIELD_ORDER, doc.body.trim()).as_bytes(),
    )?;
    get(vault, id)
}

/// Removes the capture's Markdown file and screenshot.
pub fn delete(vault: &Vault, id: &str) -> Result<()> {
    let capture = get(vault, id)?;
    if let Some(screenshot) = &capture.screenshot_path {
        let _ = fs::remove_file(screenshot);
    }
    for ext in ["jpg", "png", "webp"] {
        let _ = fs::remove_file(vault.inbox_dir().join(format!("{id}.{ext}")));
    }
    fs::remove_file(md_path(vault, id))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Duration, TimeZone};

    fn vault() -> (tempfile::TempDir, Vault) {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::new(dir.path().join("vault"));
        vault.init().unwrap();
        (dir, vault)
    }

    fn t0() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 3, 1, 10, 15, 2).unwrap()
    }

    fn page(url: &str) -> NewCapture {
        NewCapture {
            app: "Safari".into(),
            title: "Entropy - Wikipedia".into(),
            url: Some(url.into()),
            text: Some("Entropy is a scientific concept…".into()),
            screenshot_bytes: Some(b"\xff\xd8\xff\xe0 fake jpeg".to_vec()),
            ..Default::default()
        }
    }

    #[test]
    fn add_writes_markdown_and_screenshot() {
        let (_dir, vault) = vault();
        let (capture, created) =
            add(&vault, page("https://en.wikipedia.org/wiki/Entropy"), t0()).unwrap();
        assert!(created);
        assert!(capture.id.starts_with("20260301T101502-"));
        assert_eq!(capture.captured_at, "2026-03-01T10:15:02Z");
        assert_eq!(capture.status, CaptureStatus::Pending);
        assert_eq!(
            capture.chars,
            "Entropy is a scientific concept…".chars().count()
        );
        assert_eq!(capture.error, None);
        let shot = PathBuf::from(capture.screenshot_path.clone().unwrap());
        assert!(shot.is_absolute());
        assert_eq!(shot, vault.inbox_dir().join(format!("{}.jpg", capture.id)));
        assert!(shot.is_file());

        let raw = fs::read_to_string(md_path(&vault, &capture.id)).unwrap();
        assert!(raw.contains("\nstatus: pending\n"), "{raw}");
        assert!(
            raw.contains(&format!("\nscreenshot: \"{}.jpg\"\n", capture.id)),
            "{raw}"
        );
        assert!(raw.contains("\nurl: \"https://en.wikipedia.org/wiki/Entropy\"\n"));
        assert!(raw.ends_with("Entropy is a scientific concept…\n"));
        assert_eq!(
            text(&vault, &capture.id).unwrap().trim(),
            "Entropy is a scientific concept…"
        );
    }

    #[test]
    fn json_contract() {
        let (_dir, vault) = vault();
        let (capture, _) = add(
            &vault,
            NewCapture {
                app: "Preview".into(),
                title: "paper.pdf".into(),
                document_path: Some("/Users/me/paper.pdf".into()),
                ..Default::default()
            },
            t0(),
        )
        .unwrap();
        let json = serde_json::to_value(&capture).unwrap();
        assert_eq!(json["capturedAt"], "2026-03-01T10:15:02Z");
        assert_eq!(json["documentPath"], "/Users/me/paper.pdf");
        assert_eq!(json["screenshotPath"], Value::Null);
        assert_eq!(json["url"], Value::Null);
        assert_eq!(json["chars"], 0);
        assert_eq!(json["status"], "pending");
        assert_eq!(json["error"], Value::Null);
        assert_eq!(json["notes"], serde_json::json!([]));
        assert_eq!(json["title"], "paper.pdf");
    }

    #[test]
    fn what_the_agent_records_survives_status_changes() {
        let (_dir, vault) = vault();
        let (capture, _) = add(
            &vault,
            NewCapture {
                text: Some("Body text".into()),
                ..Default::default()
            },
            t0(),
        )
        .unwrap();
        // No window title: the title is empty, not a placeholder.
        assert_eq!(capture.title, "");
        assert_eq!(capture.url, None);
        assert!(capture.notes.is_empty());

        // The agent fills in the title, the URL and the notes it wrote.
        let path = md_path(&vault, &capture.id);
        let raw = fs::read_to_string(&path).unwrap();
        let edited = raw
            .replace("\ntitle: \"\"\n", "\ntitle: \"Hugo Chávez — Wikipedia\"\n")
            .replace(
                "\nurl:\n",
                "\nurl: https://en.wikipedia.org/wiki/Hugo_Ch%C3%A1vez\n",
            )
            .replace("status: pending", "status: processed")
            .replace(
                "\nerror:\n",
                "\nerror:\nnotes:\n  - concepts/hugo-chavez\n  - concepts/Chavismo.md\n  - \"[[Missing]]\"\n",
            );
        assert_ne!(edited, raw);
        fs::write(&path, edited).unwrap();
        let read = get(&vault, &capture.id).unwrap();
        assert_eq!(read.title, "Hugo Chávez — Wikipedia");
        assert_eq!(
            read.url.as_deref(),
            Some("https://en.wikipedia.org/wiki/Hugo_Ch%C3%A1vez")
        );
        assert_eq!(read.status, CaptureStatus::Processed);
        assert_eq!(
            read.notes,
            [
                "concepts/hugo-chavez",
                "concepts/Chavismo.md",
                "[[Missing]]"
            ]
        );

        // The core rewriting the status keeps all of it.
        let retried = set_status(&vault, &capture.id, CaptureStatus::Pending, None).unwrap();
        assert_eq!(retried.title, read.title);
        assert_eq!(retried.url, read.url);
        assert_eq!(retried.notes, read.notes);
        assert_eq!(retried.chars, "Body text".chars().count());
        let failed = set_status(&vault, &capture.id, CaptureStatus::Failed, Some("x")).unwrap();
        assert_eq!(failed.notes, read.notes);

        // Only notes that exist are reported, under their canonical ids.
        fs::write(
            vault.concepts_dir().join("hugo-chavez.md"),
            "# Hugo Chávez\n",
        )
        .unwrap();
        fs::write(vault.concepts_dir().join("chavismo.md"), "# Chavismo\n").unwrap();
        let mut captures = vec![failed];
        resolve_notes(&mut captures, &VaultIndex::scan(&vault).unwrap());
        assert_eq!(
            captures[0].notes,
            ["concepts/hugo-chavez", "concepts/chavismo"]
        );
    }

    #[test]
    fn screenshot_file_is_moved_and_keeps_png_extension() {
        let (dir, vault) = vault();
        let tmp = dir.path().join("shot.PNG");
        fs::write(&tmp, b"\x89PNG....").unwrap();
        let (capture, _) = add(
            &vault,
            NewCapture {
                app: "Books".into(),
                title: "Chapter 3".into(),
                screenshot_path: Some(tmp.clone()),
                ..Default::default()
            },
            t0(),
        )
        .unwrap();
        assert!(!tmp.exists());
        let shot = capture.screenshot_path.unwrap();
        assert!(shot.ends_with(".png"));
        assert_eq!(fs::read(shot).unwrap(), b"\x89PNG....");
    }

    #[test]
    fn dedups_same_page_within_window() {
        let (dir, vault) = vault();
        let (first, _) = add(&vault, page("https://a.example/x"), t0()).unwrap();

        let tmp = dir.path().join("again.jpg");
        fs::write(&tmp, b"x").unwrap();
        let mut again = page("https://a.example/x");
        again.screenshot_bytes = None;
        again.screenshot_path = Some(tmp.clone());
        let (second, created) = add(&vault, again, t0() + Duration::seconds(30)).unwrap();
        assert!(!created);
        assert_eq!(second.id, first.id);
        assert!(!tmp.exists(), "unused temp screenshot is cleaned up");

        // Different URL: new capture.
        let (third, created) = add(
            &vault,
            page("https://a.example/y"),
            t0() + Duration::seconds(31),
        )
        .unwrap();
        assert!(created);
        // The newest pending capture is now /y, so /x is new again.
        let (_, created) = add(
            &vault,
            page("https://a.example/x"),
            t0() + Duration::seconds(32),
        )
        .unwrap();
        assert!(created);
        // Outside the window.
        let (_, created) = add(
            &vault,
            page("https://a.example/x"),
            t0() + Duration::seconds(200),
        )
        .unwrap();
        assert!(created);
        assert_eq!(list(&vault).unwrap().len(), 4);
        assert_ne!(third.id, first.id);
    }

    #[test]
    fn dedups_by_app_and_title_without_url_and_only_when_pending() {
        let (_dir, vault) = vault();
        let pdf = || NewCapture {
            app: "Preview".into(),
            title: "paper.pdf".into(),
            ..Default::default()
        };
        let (first, _) = add(&vault, pdf(), t0()).unwrap();
        let (same, created) = add(&vault, pdf(), t0() + Duration::seconds(5)).unwrap();
        assert!(!created);
        assert_eq!(same.id, first.id);
        let mut other = pdf();
        other.title = "other.pdf".into();
        assert!(add(&vault, other, t0() + Duration::seconds(6)).unwrap().1);

        let (_dir, vault) = self::vault();
        let (first, _) = add(&vault, pdf(), t0()).unwrap();
        set_status(&vault, &first.id, CaptureStatus::Processed, None).unwrap();
        assert!(add(&vault, pdf(), t0() + Duration::seconds(5)).unwrap().1);
    }

    #[test]
    fn list_is_newest_first() {
        let (_dir, vault) = vault();
        let mut ids = Vec::new();
        for i in 0..3 {
            let (c, _) = add(
                &vault,
                page(&format!("https://e.example/{i}")),
                t0() + Duration::minutes(i),
            )
            .unwrap();
            ids.push(c.id);
        }
        let listed: Vec<String> = list(&vault).unwrap().into_iter().map(|c| c.id).collect();
        ids.reverse();
        assert_eq!(listed, ids);
        assert!(list(&Vault::new("/nonexistent/vault")).unwrap().is_empty());
    }

    #[test]
    fn set_status_preserves_content_and_clears_error() {
        let (_dir, vault) = vault();
        let (capture, _) = add(&vault, page("https://a.example/x"), t0()).unwrap();
        let failed = set_status(
            &vault,
            &capture.id,
            CaptureStatus::Failed,
            Some("agent\ncrashed: boom"),
        )
        .unwrap();
        assert_eq!(failed.status, CaptureStatus::Failed);
        assert_eq!(failed.error.as_deref(), Some("agent crashed: boom"));
        assert_eq!(failed.title, capture.title);
        assert_eq!(failed.chars, capture.chars);
        assert_eq!(failed.screenshot_path, capture.screenshot_path);

        let retried = set_status(&vault, &capture.id, CaptureStatus::Pending, None).unwrap();
        assert_eq!(retried, capture);
        assert!(matches!(
            set_status(&vault, "nope", CaptureStatus::Pending, None),
            Err(Error::NotFound(_))
        ));
    }

    #[test]
    fn reads_agent_edited_files_leniently() {
        let (_dir, vault) = vault();
        let (capture, _) = add(&vault, page("https://a.example/x"), t0()).unwrap();
        let path = md_path(&vault, &capture.id);
        let raw = fs::read_to_string(&path).unwrap();

        fs::write(&path, raw.replace("status: pending", "status: Processed")).unwrap();
        assert_eq!(
            get(&vault, &capture.id).unwrap().status,
            CaptureStatus::Processed
        );

        // Unquoted colon makes the YAML invalid; still readable.
        fs::write(
            &path,
            raw.replace("status: pending", "status: failed")
                .replace("error:", "error: not learning material: a chat window"),
        )
        .unwrap();
        let got = get(&vault, &capture.id).unwrap();
        assert_eq!(got.status, CaptureStatus::Failed);
        assert_eq!(
            got.error.as_deref(),
            Some("not learning material: a chat window")
        );
        assert_eq!(got.url.as_deref(), Some("https://a.example/x"));

        // An agent cannot change a capture's identity.
        fs::write(
            &path,
            raw.replace(&format!("id: \"{}\"", capture.id), "id: other"),
        )
        .unwrap();
        assert_eq!(get(&vault, &capture.id).unwrap().id, capture.id);
    }

    #[test]
    fn delete_removes_both_files_and_rejects_bad_ids() {
        let (_dir, vault) = vault();
        let (capture, _) = add(&vault, page("https://a.example/x"), t0()).unwrap();
        delete(&vault, &capture.id).unwrap();
        assert_eq!(fs::read_dir(vault.inbox_dir()).unwrap().count(), 0);
        assert!(matches!(
            delete(&vault, &capture.id),
            Err(Error::NotFound(_))
        ));
        assert!(matches!(get(&vault, "../CLAUDE"), Err(Error::Invalid(_))));
        assert!(matches!(delete(&vault, ""), Err(Error::Invalid(_))));
    }

    #[test]
    fn ids_are_unique_within_one_second() {
        let ids: std::collections::HashSet<String> = (0..200).map(|_| new_id(t0())).collect();
        assert_eq!(ids.len(), 200);
    }
}
