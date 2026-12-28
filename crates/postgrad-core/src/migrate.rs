//! Keeps the vault native to Obsidian: a note's file name is its title, and
//! every link is written with the target's file name.
//!
//! Obsidian resolves `[[links]]` by file name only (a `title` or an alias in
//! the frontmatter does not make a link resolve), so a note stored as
//! `concepts/bolivarian-revolution.md` and linked as
//! `[[Bolivarian Revolution]]` is a broken link there, and clicking it
//! creates an empty `Bolivarian Revolution.md`. [`migrate`] repairs a vault
//! in that state and keeps it from drifting back, whatever an agent writes.
//! It needs no agent, loses nothing, and changes nothing on a second run.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::Write;
use std::path::Path;

use chrono::{SecondsFormat, Utc};
use serde_json::Value;

use crate::capture;
use crate::error::Result;
use crate::frontmatter;
use crate::notes::{
    inline_code_re, is_fence, mdlink_re, move_to_trash, name_key, normalize_path, percent_decode,
    stem_of, wikilink_re, NoteKind, ParsedNote, VaultIndex,
};
use crate::vault::{atomic_write, note_file_name, Vault};

/// A note whose file was renamed to its title.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rename {
    /// The note's id before.
    pub from: String,
    /// And now.
    pub to: String,
}

/// A note that could not be given the file name its title asks for, because
/// another file has it. Both are left as they are.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Conflict {
    pub note_id: String,
    /// The file name (without `.md`) the note should have.
    pub wanted: String,
    /// Id of the note that has that name, or the reason the rename failed.
    pub held_by: String,
}

/// What one run of [`migrate`] did.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MigrationReport {
    /// Ids of the empty stray notes that were moved to `.trash/`.
    pub trashed: Vec<String>,
    pub renamed: Vec<Rename>,
    /// Ids of the notes in which links were rewritten.
    pub relinked: Vec<String>,
    /// Ids of the captures whose `notes` list was rewritten.
    pub captures: Vec<String>,
    /// Not a change: these are reported on every run until they are solved.
    pub conflicts: Vec<Conflict>,
}

impl MigrationReport {
    /// Whether anything in the vault was changed.
    pub fn changed(&self) -> bool {
        !(self.trashed.is_empty()
            && self.renamed.is_empty()
            && self.relinked.is_empty()
            && self.captures.is_empty())
    }
}

/// Brings the vault in line with the file-name and link conventions:
///
/// 1. moves the empty notes Obsidian created for unresolved links to
///    `.trash/`;
/// 2. renames every note in `concepts/` and `sources/` whose file name is
///    not the one its title gives ([`note_file_name`]), adding the old name
///    to its `aliases`;
/// 3. rewrites every link that leads to a note so that it is written with
///    that note's file name;
/// 4. rewrites the `notes` lists of the captures to the notes' ids.
///
/// Returns what it did and the index of the vault as it is afterwards. The
/// caller follows up with what is keyed by note id outside the notes (the
/// review database, the tutor sessions).
pub fn migrate(vault: &Vault) -> Result<(MigrationReport, VaultIndex)> {
    let mut report = MigrationReport::default();
    let mut lines: Vec<String> = Vec::new();
    let mut index = VaultIndex::scan(vault)?;

    if trash_strays(vault, &index, &mut report, &mut lines)? {
        index = VaultIndex::scan(vault)?;
    }
    let mut old_names: HashMap<String, String> = HashMap::new();
    rename_notes(vault, &index, &mut report, &mut old_names, &mut lines);
    if !report.renamed.is_empty() {
        index = VaultIndex::scan(vault)?;
    }
    report.relinked = relink(&index, &old_names, &mut lines)?;
    report.captures = capture::canonicalize_notes(vault, &index)?;
    for id in &report.captures {
        lines.push(format!("updated the notes list of inbox/{id}.md"));
    }
    for conflict in &report.conflicts {
        lines.push(format!(
            "conflict: {}.md should be named \"{}.md\" after its title, but {}; both were left as they are",
            conflict.note_id, conflict.wanted, conflict.held_by
        ));
    }
    log(vault, &lines);
    Ok((report, index))
}

/// Appends lines to the migration log, each with the time. A line that says
/// a conflict still exists is written once, not on every run. Failing to
/// write the log is not an error.
pub fn log(vault: &Vault, lines: &[String]) {
    if lines.is_empty() {
        return;
    }
    let path = vault.migration_log_path();
    let existing = fs::read_to_string(&path).unwrap_or_default();
    let known: HashSet<&str> = existing
        .lines()
        .filter_map(|line| line.split_once(' ').map(|(_, message)| message))
        .collect();
    let now = Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true);
    let mut out = String::new();
    for line in lines {
        if line.starts_with("conflict:") && known.contains(line.as_str()) {
            continue;
        }
        out.push_str(&format!("{now} {line}\n"));
    }
    if out.is_empty() {
        return;
    }
    let _ = fs::create_dir_all(vault.state_dir());
    if let Ok(mut file) = fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = file.write_all(out.as_bytes());
    }
}

// ----- stray notes ---------------------------------------------------------

fn is_empty_value(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::String(text) => text.trim().is_empty(),
        Value::Array(items) => items.iter().all(is_empty_value),
        Value::Object(map) => map.values().all(is_empty_value),
        Value::Bool(_) | Value::Number(_) => false,
    }
}

/// A note with nothing in it: no body text, and no frontmatter or one whose
/// keys all have empty values.
fn is_blank(note: &ParsedNote) -> bool {
    note.body.trim().is_empty() && note.frontmatter.values().all(is_empty_value)
}

/// Moves to the trash the blank notes that carry the name (file name, title
/// or alias) of another, non-blank note: what Obsidian creates when a link
/// that it cannot resolve is clicked.
fn trash_strays(
    vault: &Vault,
    index: &VaultIndex,
    report: &mut MigrationReport,
    lines: &mut Vec<String>,
) -> Result<bool> {
    let blank: Vec<&ParsedNote> = index.notes().iter().filter(|n| is_blank(n)).collect();
    if blank.is_empty() {
        return Ok(false);
    }
    // Every name of every note that has content, with the id of its note.
    let mut names: HashMap<String, &str> = HashMap::new();
    for note in index.notes().iter().filter(|n| !is_blank(n)) {
        let own = [stem_of(&note.id), note.title.as_str()];
        for name in own
            .into_iter()
            .chain(note.aliases.iter().map(String::as_str))
        {
            names.entry(name_key(name)).or_insert(&note.id);
        }
    }
    for note in blank {
        let key = name_key(stem_of(&note.id));
        let owner = names
            .get(&key)
            .or_else(|| names.get(&key.replace('-', " ")))
            .or_else(|| names.get(&key.replace(' ', "-")));
        let Some(owner) = owner else {
            continue;
        };
        // Blank as parsed; the file is kept byte for byte all the same.
        let Ok(text) = fs::read_to_string(&note.path) else {
            continue;
        };
        let trashed = move_to_trash(vault, note, &text)?;
        lines.push(format!(
            "trashed {}.md -> {trashed} (an empty note with the name of {owner}.md)",
            note.id
        ));
        report.trashed.push(note.id.clone());
    }
    Ok(!report.trashed.is_empty())
}

// ----- file names ----------------------------------------------------------

#[cfg(unix)]
fn same_file(a: &Path, b: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    match (fs::metadata(a), fs::metadata(b)) {
        (Ok(a), Ok(b)) => a.dev() == b.dev() && a.ino() == b.ino(),
        _ => false,
    }
}

#[cfg(not(unix))]
fn same_file(_a: &Path, _b: &Path) -> bool {
    false
}

/// Renames a file without ever replacing another one. `Ok(false)` when the
/// name is taken. A name that differs only in case from the file's own is
/// not taken on a case-insensitive file system: there `to` is `from`.
fn rename_file(from: &Path, to: &Path) -> std::io::Result<bool> {
    if to.symlink_metadata().is_ok() && !same_file(from, to) {
        return Ok(false);
    }
    fs::rename(from, to)?;
    Ok(true)
}

/// Whether the note is one the app keeps named after its title: a note in
/// `concepts/` or in the `sources/` of an older vault. Notes elsewhere are
/// the owner's.
fn is_managed(note: &ParsedNote) -> bool {
    matches!(note.kind, NoteKind::Concept | NoteKind::Source)
}

fn rename_notes(
    vault: &Vault,
    index: &VaultIndex,
    report: &mut MigrationReport,
    old_names: &mut HashMap<String, String>,
    lines: &mut Vec<String>,
) {
    use unicode_normalization::UnicodeNormalization;

    let notes = index.notes();
    // Who has which file name, anywhere in the vault: a link is a bare file
    // name, so a name is given to one note only.
    let mut holders: HashMap<String, Vec<usize>> = HashMap::new();
    for (i, note) in notes.iter().enumerate() {
        holders
            .entry(name_key(stem_of(&note.id)))
            .or_default()
            .push(i);
    }
    // Notes to rename, with the name each should have. Concepts first, so
    // that a concept gets a name a source note also wants.
    let mut pending: Vec<(usize, String)> = notes
        .iter()
        .enumerate()
        .filter(|(_, note)| is_managed(note))
        .filter_map(|(i, note)| {
            let wanted = note_file_name(&note.title)?;
            let stem: String = stem_of(&note.id).nfc().collect();
            (stem != wanted).then_some((i, wanted))
        })
        .collect();
    pending.sort_by_key(|(i, _)| (notes[*i].kind != NoteKind::Concept, *i));

    let mut failed: Vec<Conflict> = Vec::new();
    loop {
        let mut progress = false;
        let mut blocked = Vec::new();
        for (i, wanted) in pending {
            let note = &notes[i];
            let key = name_key(&wanted);
            let taken = holders
                .get(&key)
                .is_some_and(|who| who.iter().any(|&j| j != i));
            if taken {
                blocked.push((i, wanted));
                continue;
            }
            let dir = note.id.rsplit_once('/').map_or("", |(dir, _)| dir);
            let new_id = format!("{dir}/{wanted}");
            let to = note.path.with_file_name(format!("{wanted}.md"));
            let old_stem = stem_of(&note.id).to_string();
            match rename_with_alias(note, &to, &wanted) {
                Ok(true) => {
                    if let Some(who) = holders.get_mut(&name_key(&old_stem)) {
                        who.retain(|&j| j != i);
                    }
                    holders.entry(key).or_default().push(i);
                    lines.push(format!("renamed {}.md -> {new_id}.md", note.id));
                    old_names.insert(name_key(&old_stem), new_id.clone());
                    report.renamed.push(Rename {
                        from: note.id.clone(),
                        to: new_id,
                    });
                    progress = true;
                }
                Ok(false) => failed.push(Conflict {
                    note_id: note.id.clone(),
                    wanted: wanted.clone(),
                    held_by: format!("{} is in the way", vault.display_path(&to)),
                }),
                Err(err) => failed.push(Conflict {
                    note_id: note.id.clone(),
                    wanted: wanted.clone(),
                    held_by: format!("the file could not be renamed ({err})"),
                }),
            }
        }
        pending = blocked;
        // A rename may have freed the name another note was waiting for.
        if !progress || pending.is_empty() {
            break;
        }
    }
    for (i, wanted) in pending {
        let holder = holders
            .get(&name_key(&wanted))
            .and_then(|who| who.iter().find(|&&j| j != i))
            .map_or_else(String::new, |&j| notes[j].id.clone());
        // The holder may itself have been renamed in this run.
        let holder = report
            .renamed
            .iter()
            .find(|rename| rename.from == holder)
            .map_or(holder, |rename| rename.to.clone());
        report.conflicts.push(Conflict {
            note_id: notes[i].id.clone(),
            wanted,
            held_by: format!("{holder}.md has that name"),
        });
    }
    report.conflicts.extend(failed);
    report.conflicts.sort_by(|a, b| a.note_id.cmp(&b.note_id));
}

/// Renames one note's file, first recording its old file name among its
/// aliases, so that whatever still refers to the old name finds the note.
fn rename_with_alias(note: &ParsedNote, to: &Path, wanted: &str) -> std::io::Result<bool> {
    if to.symlink_metadata().is_ok() && !same_file(&note.path, to) {
        return Ok(false);
    }
    let old_stem = stem_of(&note.id);
    let old_key = name_key(old_stem);
    let known = old_key == name_key(wanted)
        || old_key == name_key(&note.title)
        || note.aliases.iter().any(|alias| name_key(alias) == old_key);
    if !known {
        let text = fs::read_to_string(&note.path)?;
        if let Some(with_alias) = frontmatter::add_alias(&text, old_stem) {
            if with_alias != text {
                atomic_write(&note.path, with_alias.as_bytes())
                    .map_err(|err| std::io::Error::other(err.to_string()))?;
            }
        }
    }
    rename_file(&note.path, to)
}

// ----- links ---------------------------------------------------------------

/// What a link is rewritten to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkTarget {
    /// The text that goes between `[[` and `]]`: the target's file name
    /// without `.md`, or its whole id when two notes share that file name.
    pub name: String,
    /// The target's id (vault-relative path without `.md`).
    pub id: String,
}

/// Rewrites the links of every note, so that each one that leads to a note
/// is written with that note's file name. Returns the ids of the notes that
/// were changed.
fn relink(
    index: &VaultIndex,
    old_names: &HashMap<String, String>,
    lines: &mut Vec<String>,
) -> Result<Vec<String>> {
    let mut stems: HashMap<String, usize> = HashMap::new();
    for note in index.notes() {
        *stems.entry(name_key(stem_of(&note.id))).or_default() += 1;
    }
    let target = |note: &ParsedNote| {
        let stem = stem_of(&note.id);
        LinkTarget {
            name: if stems.get(&name_key(stem)) == Some(&1) {
                stem.to_string()
            } else {
                note.id.clone()
            },
            id: note.id.clone(),
        }
    };
    let mut changed = Vec::new();
    for note in index.notes() {
        if note.link_targets.is_empty() {
            continue;
        }
        let resolve = |written: &str| {
            index
                .resolve_link(written, &note.id)
                .or_else(|| {
                    // A note renamed in this run whose old name could not
                    // be recorded as an alias.
                    let written = written.trim().trim_end_matches(".md").replace('\\', "/");
                    let id = old_names.get(&name_key(stem_of(&written)))?;
                    index.get(id)
                })
                .map(target)
        };
        let Ok(text) = fs::read_to_string(&note.path) else {
            continue;
        };
        let start = frontmatter::body_start(&text);
        let Some((body, count)) = rewrite_links(&text[start..], &note.id, &resolve) else {
            continue;
        };
        atomic_write(&note.path, format!("{}{body}", &text[..start]).as_bytes())?;
        let plural = if count == 1 { "link" } else { "links" };
        lines.push(format!("relinked {}.md ({count} {plural})", note.id));
        changed.push(note.id.clone());
    }
    Ok(changed)
}

/// The form in which two link texts read the same: case, hyphens and
/// underscores aside.
fn reads_like(text: &str) -> String {
    name_key(text).replace(['-', '_'], " ")
}

/// Whether `text` is the slug of `name`: its words in lowercase ASCII
/// (accents dropped), joined by hyphens or underscores. Nobody means a slug
/// to be read, so a link written with one needs no label to keep its text.
fn is_slug_of(text: &str, name: &str) -> bool {
    use unicode_normalization::char::is_combining_mark;
    use unicode_normalization::UnicodeNormalization;

    let slug_like = !text.is_empty()
        && text
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '-' | '_'));
    let words = |text: &str| -> Vec<String> {
        let plain: String = text
            .nfd()
            .filter(|c| !is_combining_mark(*c))
            .collect::<String>()
            .to_lowercase();
        plain
            .split(|c: char| !c.is_alphanumeric())
            .filter(|word| !word.is_empty())
            .map(str::to_string)
            .collect()
    };
    slug_like && words(text) == words(name)
}

/// Characters of a path that are escaped in the address of a Markdown link.
fn encode_href(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    for c in path.chars() {
        match c {
            ' ' => out.push_str("%20"),
            '(' => out.push_str("%28"),
            ')' => out.push_str("%29"),
            '%' => out.push_str("%25"),
            '<' => out.push_str("%3C"),
            '>' => out.push_str("%3E"),
            other => out.push(other),
        }
    }
    out
}

/// The path from the directory of note `from_id` to note `to_id`.
fn relative_path(from_id: &str, to_id: &str) -> String {
    let from: Vec<&str> = from_id.split('/').collect();
    let from = &from[..from.len() - 1];
    let to: Vec<&str> = to_id.split('/').collect();
    let shared = from
        .iter()
        .zip(&to[..to.len() - 1])
        .take_while(|(a, b)| a == b)
        .count();
    let mut parts: Vec<&str> = vec![".."; from.len() - shared];
    parts.extend(&to[shared..]);
    parts.join("/")
}

/// Rewrites the links in the body of note `from_id`: every `[[wikilink]]`
/// and relative Markdown link for which `resolve` finds a note is written
/// with that note's file name. A `|label` and a `#heading` are kept; a link
/// without a label keeps reading as it did, by getting its old text as the
/// label, unless that differs from the new target only in case, hyphens or
/// underscores, or is its slug. Fenced code blocks and inline code are not touched.
///
/// Returns the new body and the number of links changed, or `None` when
/// nothing changes.
pub fn rewrite_links(
    body: &str,
    from_id: &str,
    resolve: &dyn Fn(&str) -> Option<LinkTarget>,
) -> Option<(String, usize)> {
    let mut out = String::with_capacity(body.len());
    let mut count = 0;
    let mut in_fence = false;
    for line in body.split_inclusive('\n') {
        if is_fence(line) {
            in_fence = !in_fence;
            out.push_str(line);
            continue;
        }
        if in_fence || !(line.contains("[[") || line.contains("](")) {
            out.push_str(line);
            continue;
        }
        let code: Vec<(usize, usize)> = inline_code_re()
            .find_iter(line)
            .map(|m| (m.start(), m.end()))
            .collect();
        let in_code = |at: usize| code.iter().any(|&(start, end)| start <= at && at < end);
        let in_table = line.trim_start().starts_with('|');

        let wiki = wikilink_re().replace_all(line, |caps: &regex::Captures<'_>| {
            let whole = caps.get(0).map_or("", |m| m.as_str());
            if in_code(caps.get(0).map_or(0, |m| m.start())) {
                return whole.to_string();
            }
            match rewrite_wikilink(&caps[1], in_table, resolve) {
                Some(inner) => {
                    count += 1;
                    format!("[[{inner}]]")
                }
                None => whole.to_string(),
            }
        });
        // Positions moved; inline code is found again in the new line.
        let code: Vec<(usize, usize)> = inline_code_re()
            .find_iter(&wiki)
            .map(|m| (m.start(), m.end()))
            .collect();
        let in_code = |at: usize| code.iter().any(|&(start, end)| start <= at && at < end);
        let md = mdlink_re().replace_all(&wiki, |caps: &regex::Captures<'_>| {
            let (Some(whole), Some(href)) = (caps.get(0), caps.get(1)) else {
                return String::new();
            };
            let unchanged = whole.as_str().to_string();
            if in_code(whole.start()) || href.as_str().contains("://") {
                return unchanged;
            }
            let written = percent_decode(href.as_str());
            let Some(target) = resolve(&written) else {
                return unchanged;
            };
            let file = format!("{}.md", target.id);
            let dir = from_id.rsplit_once('/').map_or("", |(dir, _)| dir);
            let spelled = written.replace('\\', "/");
            if normalize_path(&format!("{dir}/{spelled}")) == file
                || normalize_path(&spelled) == file
            {
                return unchanged;
            }
            count += 1;
            let new_href = encode_href(&format!("{}.md", relative_path(from_id, &target.id)));
            format!(
                "{}{new_href}{}",
                &wiki[whole.start()..href.start()],
                &wiki[href.end()..whole.end()]
            )
        });
        out.push_str(&md);
    }
    (count > 0).then_some((out, count))
}

/// The new text between `[[` and `]]`, or `None` to leave the link alone.
fn rewrite_wikilink(
    inner: &str,
    in_table: bool,
    resolve: &dyn Fn(&str) -> Option<LinkTarget>,
) -> Option<String> {
    let (left, label) = match inner.split_once('|') {
        Some((left, label)) => (left, Some(label)),
        None => (inner, None),
    };
    // In a table the bar is escaped: `[[Target\|label]]`.
    let escaped = label.is_some() && left.ends_with('\\');
    let left = left.strip_suffix('\\').filter(|_| escaped).unwrap_or(left);
    let (written, heading) = match left.split_once('#') {
        Some((written, heading)) => (written, Some(heading)),
        None => (left, None),
    };
    let target = resolve(written.trim())?;
    if written == target.name {
        return None;
    }
    let mut out = target.name.clone();
    if let Some(heading) = heading {
        out.push('#');
        out.push_str(heading);
    }
    let bar = if escaped || (in_table && label.is_none()) {
        "\\|"
    } else {
        "|"
    };
    match label {
        Some(label) => {
            out.push_str(bar);
            out.push_str(label);
        }
        // The link was its own text: keep it reading as it did.
        None if heading.is_none() => {
            let shown = written.trim();
            let plain = shown.trim_end_matches(".md");
            let same = reads_like(plain) == reads_like(&target.name)
                // Written as a path, which the file name alone replaces.
                || (plain.contains('/')
                    && reads_like(stem_of(plain)) == reads_like(&target.name))
                || is_slug_of(stem_of(plain), stem_of(&target.name));
            if !same {
                out.push_str(bar);
                out.push_str(shown);
            }
        }
        None => {}
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::notes::extract_links;
    use std::path::PathBuf;

    fn vault() -> (tempfile::TempDir, Vault) {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::new(dir.path());
        vault.init().unwrap();
        (dir, vault)
    }

    fn write(vault: &Vault, rel: &str, text: &str) {
        let path = vault.root().join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn read(vault: &Vault, rel: &str) -> String {
        fs::read_to_string(vault.root().join(rel)).unwrap()
    }

    /// Every file below the vault, as sorted vault-relative paths, without
    /// the app's own state and the instruction files.
    fn files(vault: &Vault) -> Vec<String> {
        let mut files: Vec<String> = walkdir::WalkDir::new(vault.root())
            .into_iter()
            .filter_map(|entry| entry.ok())
            .filter(|entry| entry.file_type().is_file())
            .map(|entry| vault.display_path(entry.path()))
            .filter(|rel| !rel.starts_with(".postgrad/") && !rel.ends_with("CLAUDE.md"))
            .filter(|rel| !rel.ends_with("AGENTS.md"))
            .collect();
        files.sort();
        files
    }

    /// The links Obsidian would not resolve: it finds a link's target by
    /// file name alone (ignoring case), or by its path from the vault root
    /// when the link is written as a path. Titles and aliases do not count.
    fn obsidian_unresolved(vault: &Vault) -> Vec<(String, String)> {
        let index = VaultIndex::scan(vault).unwrap();
        let ids: HashSet<String> = index.notes().iter().map(|n| n.id.to_lowercase()).collect();
        let stems: HashSet<String> = ids.iter().map(|id| stem_of(id).to_string()).collect();
        let mut unresolved = Vec::new();
        for note in index.notes() {
            for target in extract_links(&note.body) {
                let lower = target.to_lowercase();
                let found = if lower.contains('/') {
                    let dir = note.id.rsplit_once('/').map_or("", |(dir, _)| dir);
                    ids.contains(&normalize_path(&lower))
                        || ids.contains(&normalize_path(&format!("{dir}/{lower}").to_lowercase()))
                } else {
                    stems.contains(&lower)
                };
                if !found {
                    unresolved.push((note.id.clone(), target));
                }
            }
        }
        unresolved
    }

    fn names(names: &[(&str, &str)]) -> impl Fn(&str) -> Option<LinkTarget> {
        let map: HashMap<String, LinkTarget> = names
            .iter()
            .map(|(written, id)| {
                let target = LinkTarget {
                    name: stem_of(id).to_string(),
                    id: id.to_string(),
                };
                (name_key(written), target)
            })
            .collect();
        move |written: &str| {
            let written = written.trim().trim_end_matches(".md");
            map.get(&name_key(stem_of(written))).cloned()
        }
    }

    #[test]
    fn links_are_rewritten_to_file_names() {
        let resolve = names(&[
            ("bolivarian-revolution", "concepts/Bolivarian Revolution"),
            ("Bolivarian Revolution", "concepts/Bolivarian Revolution"),
            ("Chavismo", "concepts/Bolivarian Revolution"),
            ("hugo-chavez", "concepts/Hugo Chávez"),
            ("Hugo Chavez", "concepts/Hugo Chávez"),
            ("Hugo Chávez", "concepts/Hugo Chávez"),
            ("tcp-ip", "concepts/TCP IP"),
            ("TCP/IP", "concepts/TCP IP"),
            ("Entropy (physics)", "concepts/Entropy (physics)"),
            ("entropy-physics", "concepts/Entropy (physics)"),
        ]);
        let rewrite = |body: &str| rewrite_links(body, "concepts/x", &resolve);
        let one = |body: &str| rewrite(body).map(|(text, _)| text);

        // Already the file name: nothing to do.
        assert_eq!(
            rewrite("See [[Bolivarian Revolution]] and [[Hugo Chávez|him]].\n"),
            None
        );
        assert_eq!(rewrite("No links, [[Unknown note]], [[#Heading]].\n"), None);

        // A slug or another case reads the same: no label needed.
        assert_eq!(
            one("[[bolivarian-revolution]] [[bolivarian revolution]] [[ Bolivarian Revolution ]]")
                .unwrap(),
            "[[Bolivarian Revolution]] [[Bolivarian Revolution]] [[Bolivarian Revolution]]"
        );
        // An alias or another spelling reads differently: it becomes the label.
        assert_eq!(
            one("[[Chavismo]] under [[Hugo Chavez]]").unwrap(),
            "[[Bolivarian Revolution|Chavismo]] under [[Hugo Chávez|Hugo Chavez]]"
        );
        // Labels and headings are kept.
        assert_eq!(
            one("[[hugo-chavez|the president]], [[Chavismo#Origins]], [[chavismo#Origins|how it began]]").unwrap(),
            "[[Hugo Chávez|the president]], [[Bolivarian Revolution#Origins]], [[Bolivarian Revolution#Origins|how it began]]"
        );
        // Paths and `.md` suffixes go.
        assert_eq!(
            one("[[concepts/bolivarian-revolution]] [[Bolivarian Revolution.md]] [[concepts/hugo-chavez]]").unwrap(),
            "[[Bolivarian Revolution]] [[Bolivarian Revolution]] [[Hugo Chávez]]"
        );
        // Embeds keep their mark; tables keep their escaped bar and get one.
        assert_eq!(one("![[hugo-chavez]]").unwrap(), "![[Hugo Chávez]]");
        assert_eq!(
            one("| [[hugo-chavez\\|him]] | [[Chavismo]] |\n").unwrap(),
            "| [[Hugo Chávez\\|him]] | [[Bolivarian Revolution\\|Chavismo]] |\n"
        );
        // Code is never touched, fenced or inline.
        let code = "Real [[hugo-chavez]], `[[hugo-chavez]]` and\n```md\n[[hugo-chavez]]\n```\n~~~\n[x](hugo-chavez.md)\n~~~\nafter [[hugo-chavez]]\n";
        let (text, count) = rewrite(code).unwrap();
        assert_eq!(
            text,
            "Real [[Hugo Chávez]], `[[hugo-chavez]]` and\n```md\n[[hugo-chavez]]\n```\n~~~\n[x](hugo-chavez.md)\n~~~\nafter [[Hugo Chávez]]\n"
        );
        assert_eq!(count, 2);

        // Relative Markdown links follow the file; web links are left.
        assert_eq!(
            one("[him](hugo-chavez.md), [it](./bolivarian-revolution.md#Origins), [w](https://e.org/hugo-chavez.md), `[c](hugo-chavez.md)`").unwrap(),
            "[him](Hugo%20Chávez.md), [it](Bolivarian%20Revolution.md#Origins), [w](https://e.org/hugo-chavez.md), `[c](hugo-chavez.md)`"
        );
        assert_eq!(
            one("[e](entropy-physics.md) [t](<tcp-ip.md>)").unwrap(),
            "[e](Entropy%20%28physics%29.md) [t](<TCP%20IP.md>)"
        );
        // Written as it should be, in either spelling: left alone.
        assert_eq!(
            rewrite("[him](Hugo%20Chávez.md) [him](../concepts/Hugo%20Chávez.md)"),
            None
        );
        // From another folder the path leads there.
        assert_eq!(
            rewrite_links(
                "[him](../concepts/hugo-chavez.md)",
                "journal/2026/day",
                &resolve
            )
            .unwrap()
            .0,
            "[him](../../concepts/Hugo%20Chávez.md)"
        );
        // What is written survives a round trip through the reader.
        assert_eq!(
            extract_links("[e](Entropy%20%28physics%29.md) [him](Hugo%20Chávez.md)"),
            ["Entropy (physics)", "Hugo Chávez"]
        );
        // Line endings and everything else are kept byte for byte.
        assert_eq!(
            one("a [[hugo-chavez]]\r\n\r\nb\tc  \r\n").unwrap(),
            "a [[Hugo Chávez]]\r\n\r\nb\tc  \r\n"
        );
    }

    const HUGO: &str = "---\ntitle: Hugo Chávez\naliases: [Hugo Chavez]\ntags: [venezuela]\n---\n\n# Hugo Chávez\n\nLed the [[Bolivarian Revolution]], also called [[Chavismo]]. See [[bolivarian-revolution#Origins|its origins]] and [the note](bolivarian-revolution.md).\n\n```\n[[Bolivarian Revolution]] in code\n```\n\n## Flashcards\n\nQ: Which country did Hugo Chávez lead?\nA: Venezuela.\n";
    const REVOLUTION: &str = "---\ntitle: Bolivarian Revolution\naliases:\n  - Chavismo\n---\n\n# Bolivarian Revolution\n\nStarted by [[Hugo Chávez]] (also [[Hugo Chavez]]) in [[Venezuela]].\n\n## Origins\n\nIn 1999.\n";

    /// The vault as the owner reported it: notes stored under slugs and
    /// linked by title, and the empty note Obsidian made when one of those
    /// links was clicked.
    fn reported() -> (tempfile::TempDir, Vault) {
        let (dir, vault) = vault();
        write(&vault, "concepts/hugo-chavez.md", HUGO);
        write(&vault, "concepts/bolivarian-revolution.md", REVOLUTION);
        write(
            &vault,
            "concepts/venezuela.md",
            "# Venezuela\n\nA country. See [[Hugo Chávez]].\n",
        );
        write(
            &vault,
            "journal.md",
            "Read about [[hugo chavez]] and [[Chavismo|that movement]] today.\n",
        );
        write(&vault, "Bolivarian Revolution.md", "");
        write(
            &vault,
            "inbox/20260101T100000-0000000001.md",
            "---\nid: 20260101T100000-0000000001\ncaptured_at: 2026-01-01T10:00:00Z\nstatus: processed\ntitle: \"Hugo Chávez — Wikipedia\"\nnotes:\n  - concepts/hugo-chavez\n  - \"[[Bolivarian Revolution]]\"\n  - concepts/gone\n---\n\nPage text with [[hugo-chavez]] in it.\n",
        );
        (dir, vault)
    }

    #[test]
    fn the_reported_vault_becomes_obsidian_native() {
        let (_dir, vault) = reported();
        let before = VaultIndex::scan(&vault).unwrap();
        let graph_before = before.graph(&HashMap::new());
        // In the app everything resolved; in Obsidian next to nothing did.
        assert!(before.broken_links().is_empty());
        assert_eq!(obsidian_unresolved(&vault).len(), 6);
        assert_eq!(graph_before.nodes.len(), 5);

        let (report, index) = migrate(&vault).unwrap();
        assert_eq!(report.trashed, ["Bolivarian Revolution"]);
        assert_eq!(
            report.renamed,
            [
                Rename {
                    from: "concepts/bolivarian-revolution".into(),
                    to: "concepts/Bolivarian Revolution".into()
                },
                Rename {
                    from: "concepts/hugo-chavez".into(),
                    to: "concepts/Hugo Chávez".into()
                },
                Rename {
                    from: "concepts/venezuela".into(),
                    to: "concepts/Venezuela".into()
                },
            ]
        );
        assert_eq!(
            report.relinked,
            [
                "concepts/Bolivarian Revolution",
                "concepts/Hugo Chávez",
                "journal"
            ]
        );
        assert_eq!(report.captures, ["20260101T100000-0000000001"]);
        assert!(report.conflicts.is_empty());
        assert!(report.changed());

        // One file per note, named after its title; the stray is in the
        // trash, not gone.
        assert_eq!(
            files(&vault),
            [
                ".trash/Bolivarian Revolution.md",
                "concepts/Bolivarian Revolution.md",
                "concepts/Hugo Chávez.md",
                "concepts/Venezuela.md",
                "inbox/20260101T100000-0000000001.md",
                "journal.md",
            ]
        );
        // Obsidian resolves every link, by file name alone.
        assert_eq!(obsidian_unresolved(&vault), []);
        // The graph is the same but for the empty note and the one edge to
        // it (it had taken a link meant for the real note).
        let graph = index.graph(&HashMap::new());
        assert_eq!(graph.nodes.len(), graph_before.nodes.len() - 1);
        assert_eq!(graph.edges.len(), graph_before.edges.len() - 1);
        assert!(graph_before
            .edges
            .iter()
            .any(|edge| edge.target == "Bolivarian Revolution"));
        assert!(VaultIndex::scan(&vault).unwrap().broken_links().is_empty());

        // The notes: old file name among the aliases, links by file name,
        // labels where the text would otherwise have changed, code as it was.
        assert_eq!(
            read(&vault, "concepts/Hugo Chávez.md"),
            "---\ntitle: Hugo Chávez\naliases: [Hugo Chavez, hugo-chavez]\ntags: [venezuela]\n---\n\n# Hugo Chávez\n\nLed the [[Bolivarian Revolution]], also called [[Bolivarian Revolution|Chavismo]]. See [[Bolivarian Revolution#Origins|its origins]] and [the note](Bolivarian%20Revolution.md).\n\n```\n[[Bolivarian Revolution]] in code\n```\n\n## Flashcards\n\nQ: Which country did Hugo Chávez lead?\nA: Venezuela.\n"
        );
        assert_eq!(
            read(&vault, "concepts/Bolivarian Revolution.md"),
            "---\ntitle: Bolivarian Revolution\naliases:\n  - Chavismo\n  - bolivarian-revolution\n---\n\n# Bolivarian Revolution\n\nStarted by [[Hugo Chávez]] (also [[Hugo Chávez|Hugo Chavez]]) in [[Venezuela]].\n\n## Origins\n\nIn 1999.\n"
        );
        // A case-only rename leaves no alias behind.
        assert_eq!(
            read(&vault, "concepts/Venezuela.md"),
            "# Venezuela\n\nA country. See [[Hugo Chávez]].\n"
        );
        // The owner's own note keeps its name; its links are fixed.
        assert_eq!(
            read(&vault, "journal.md"),
            "Read about [[Hugo Chávez|hugo chavez]] and [[Bolivarian Revolution|that movement]] today.\n"
        );
        // The capture lists ids; its text is not a note and is left alone.
        let inbox = read(&vault, "inbox/20260101T100000-0000000001.md");
        assert!(inbox.contains(
            "notes: [\"concepts/Hugo Chávez\",\"concepts/Bolivarian Revolution\",\"concepts/gone\"]"
        ));
        assert!(inbox.contains("Page text with [[hugo-chavez]] in it."));
        // Old ids and names still find the notes.
        for old in [
            "concepts/hugo-chavez",
            "concepts/hugo-chavez.md",
            "hugo-chavez",
            "Hugo Chavez",
            "[[Hugo Chávez|him]]",
        ] {
            assert_eq!(index.find(old).unwrap().id, "concepts/Hugo Chávez", "{old}");
        }

        // The log says what was done, one line each.
        let log = read(&vault, ".postgrad/migration.log");
        let messages: Vec<&str> = log
            .lines()
            .map(|line| line.split_once(' ').unwrap().1)
            .collect();
        assert_eq!(
            messages,
            [
                "trashed Bolivarian Revolution.md -> .trash/Bolivarian Revolution.md (an empty note with the name of concepts/bolivarian-revolution.md)",
                "renamed concepts/bolivarian-revolution.md -> concepts/Bolivarian Revolution.md",
                "renamed concepts/hugo-chavez.md -> concepts/Hugo Chávez.md",
                "renamed concepts/venezuela.md -> concepts/Venezuela.md",
                "relinked concepts/Bolivarian Revolution.md (1 link)",
                "relinked concepts/Hugo Chávez.md (3 links)",
                "relinked journal.md (2 links)",
                "updated the notes list of inbox/20260101T100000-0000000001.md",
            ]
        );

        // A second run finds nothing to do and touches nothing.
        let snapshot: Vec<(String, String)> = files(&vault)
            .into_iter()
            .map(|rel| (rel.clone(), read(&vault, &rel)))
            .collect();
        let (again, _) = migrate(&vault).unwrap();
        assert_eq!(again, MigrationReport::default());
        assert!(!again.changed());
        let after: Vec<(String, String)> = files(&vault)
            .into_iter()
            .map(|rel| (rel.clone(), read(&vault, &rel)))
            .collect();
        assert_eq!(after, snapshot);
        assert_eq!(read(&vault, ".postgrad/migration.log"), log);
    }

    #[test]
    fn a_vault_that_follows_the_conventions_is_left_alone() {
        let (_dir, vault) = vault();
        write(
            &vault,
            "concepts/Shannon entropy.md",
            "---\ntitle: Shannon entropy\n---\n\n# Shannon entropy\n\nIn [[Bit|bits]]. `[[bit]]`\n",
        );
        write(
            &vault,
            "concepts/Bit.md",
            "# Bit\n\nSee [[Shannon entropy]] and [[Missing]].\n",
        );
        let (report, _) = migrate(&vault).unwrap();
        assert_eq!(report, MigrationReport::default());
        assert!(!vault.migration_log_path().exists());
        assert_eq!(
            obsidian_unresolved(&vault),
            [("concepts/Bit".to_string(), "Missing".to_string())]
        );
    }

    #[test]
    fn only_empty_notes_named_like_another_note_are_trashed() {
        let (_dir, vault) = vault();
        write(
            &vault,
            "concepts/Entropy.md",
            "---\ntitle: Entropy\naliases: [Disorder, S]\n---\n\nA measure.\n",
        );
        // Empty and named after another note's alias, title or file name
        // (hyphens for spaces included), anywhere outside the inbox.
        write(&vault, "Disorder.md", "\n \n");
        write(&vault, "concepts/s.md", "---\n---\n");
        write(
            &vault,
            "deep/er/ENTROPY.md",
            "---\ntags: []\ntitle:\n---\n\n",
        );
        write(&vault, ".trash/Disorder.md", "an earlier one");
        // Not empty, or named like nothing else: kept.
        write(&vault, "Entropy notes.md", "");
        write(&vault, "Mine.md", "---\ntitle: Disorder\n---\n");
        write(&vault, "S (draft).md", "S");
        write(&vault, "inbox/Entropy.md", "");

        let (report, _) = migrate(&vault).unwrap();
        assert_eq!(
            report.trashed,
            ["Disorder", "concepts/s", "deep/er/ENTROPY"]
        );
        assert_eq!(
            files(&vault),
            [
                ".trash/Disorder-2.md",
                ".trash/Disorder.md",
                ".trash/concepts/s.md",
                ".trash/deep/er/ENTROPY.md",
                "Entropy notes.md",
                "Mine.md",
                "S (draft).md",
                "concepts/Entropy.md",
                "inbox/Entropy.md",
            ]
        );
        // Kept byte for byte, whatever little was in them.
        assert_eq!(read(&vault, ".trash/Disorder-2.md"), "\n \n");
        assert_eq!(read(&vault, ".trash/Disorder.md"), "an earlier one");
        assert_eq!(read(&vault, ".trash/concepts/s.md"), "---\n---\n");
        assert_eq!(migrate(&vault).unwrap().0, MigrationReport::default());
    }

    #[test]
    fn a_note_with_content_under_the_wanted_name_is_a_conflict_and_both_stay() {
        let (_dir, vault) = vault();
        write(
            &vault,
            "concepts/bolivarian-revolution.md",
            "---\ntitle: Bolivarian Revolution\n---\n\nThe concept. [[Bolivarian Revolution]]\n",
        );
        // The owner wrote in the note Obsidian created.
        write(
            &vault,
            "Bolivarian Revolution.md",
            "My own thoughts on [[bolivarian-revolution]].\n",
        );
        // Two concept notes with one title: the first gets the name.
        write(
            &vault,
            "concepts/a-entropy.md",
            "---\ntitle: Entropy\n---\nA. [[Entropy]]\n",
        );
        write(
            &vault,
            "concepts/b-entropy.md",
            "---\ntitle: Entropy\n---\nB.\n",
        );
        // A concept and an old source note with one title: the concept wins.
        write(&vault, "sources/x.md", "---\ntitle: Bit\n---\nSource.\n");
        write(&vault, "concepts/y.md", "---\ntitle: Bit\n---\nConcept.\n");
        // A file that is not a readable note is in the way.
        fs::write(vault.root().join("concepts/Nat.md"), [0xff, 0xfe, 0x00]).unwrap();
        write(
            &vault,
            "concepts/nat-unit.md",
            "---\ntitle: Nat\n---\nA unit.\n",
        );
        let before = files(&vault).len();

        let (report, _) = migrate(&vault).unwrap();
        assert!(report.trashed.is_empty());
        assert_eq!(
            report.renamed,
            [
                Rename {
                    from: "concepts/a-entropy".into(),
                    to: "concepts/Entropy".into()
                },
                Rename {
                    from: "concepts/y".into(),
                    to: "concepts/Bit".into()
                },
            ]
        );
        let conflict = |note: &str, wanted: &str, held_by: &str| Conflict {
            note_id: note.into(),
            wanted: wanted.into(),
            held_by: held_by.into(),
        };
        assert_eq!(
            report.conflicts,
            [
                conflict(
                    "concepts/b-entropy",
                    "Entropy",
                    "concepts/Entropy.md has that name"
                ),
                conflict(
                    "concepts/bolivarian-revolution",
                    "Bolivarian Revolution",
                    "Bolivarian Revolution.md has that name"
                ),
                conflict("concepts/nat-unit", "Nat", "concepts/Nat.md is in the way"),
                conflict("sources/x", "Bit", "concepts/Bit.md has that name"),
            ]
        );
        // Nothing was lost or overwritten.
        assert_eq!(files(&vault).len(), before);
        assert_eq!(
            read(&vault, "concepts/b-entropy.md"),
            "---\ntitle: Entropy\n---\nB.\n"
        );
        assert_eq!(
            fs::read(vault.root().join("concepts/Nat.md")).unwrap(),
            [0xff, 0xfe, 0x00]
        );
        assert!(read(&vault, "Bolivarian Revolution.md").starts_with("My own thoughts"));
        assert!(read(&vault, "concepts/bolivarian-revolution.md").contains("The concept."));
        // Links still say which file they mean, so Obsidian and the app
        // agree on where each one leads.
        assert_eq!(obsidian_unresolved(&vault), []);
        assert!(read(&vault, "Bolivarian Revolution.md").contains("[[bolivarian-revolution]]"));

        // The conflicts are reported again, but logged once.
        let log = read(&vault, ".postgrad/migration.log");
        assert_eq!(log.matches("conflict: ").count(), 4);
        assert!(log.contains(
            "conflict: concepts/b-entropy.md should be named \"Entropy.md\" after its title, but concepts/Entropy.md has that name; both were left as they are"
        ));
        let (again, _) = migrate(&vault).unwrap();
        assert!(!again.changed());
        assert_eq!(again.conflicts, report.conflicts);
        assert_eq!(read(&vault, ".postgrad/migration.log"), log);
    }

    #[test]
    fn names_that_free_each_other_are_all_given() {
        let (_dir, vault) = vault();
        // `b.md` holds the name `a` wants until it is renamed itself.
        write(
            &vault,
            "concepts/a.md",
            "---\ntitle: B\n---\nNote a. [[C]]\n",
        );
        write(
            &vault,
            "concepts/b.md",
            "---\ntitle: C\n---\nNote b. [[B]] [[a]]\n",
        );
        let (report, _) = migrate(&vault).unwrap();
        assert_eq!(report.renamed.len(), 2);
        assert!(report.conflicts.is_empty());
        assert!(read(&vault, "concepts/B.md").contains("Note a. [[C]]"));
        assert!(read(&vault, "concepts/C.md").contains("Note b. [[B]] [[B|a]]"));
        assert_eq!(obsidian_unresolved(&vault), []);
        assert_eq!(migrate(&vault).unwrap().0, MigrationReport::default());
    }

    #[test]
    fn a_rename_that_only_changes_case() {
        let (_dir, vault) = vault();
        write(
            &vault,
            "concepts/shannon entropy.md",
            "---\ntitle: Shannon Entropy\n---\nBody.\n",
        );
        write(
            &vault,
            "concepts/other.md",
            "# Other\n\n[[shannon entropy]] [[Shannon entropy|it]]\n",
        );
        let (report, _) = migrate(&vault).unwrap();
        assert_eq!(
            report.renamed,
            [
                Rename {
                    from: "concepts/other".into(),
                    to: "concepts/Other".into()
                },
                Rename {
                    from: "concepts/shannon entropy".into(),
                    to: "concepts/Shannon Entropy".into()
                }
            ]
        );
        assert_eq!(
            files(&vault),
            ["concepts/Other.md", "concepts/Shannon Entropy.md"]
        );
        // No alias for a name that differs only in case.
        assert_eq!(
            read(&vault, "concepts/Shannon Entropy.md"),
            "---\ntitle: Shannon Entropy\n---\nBody.\n"
        );
        assert_eq!(
            read(&vault, "concepts/Other.md"),
            "# Other\n\n[[Shannon Entropy]] [[Shannon Entropy|it]]\n"
        );
        assert_eq!(migrate(&vault).unwrap().0, MigrationReport::default());
    }

    /// On a case-insensitive file system (macOS by default) the new name
    /// "exists" when it differs from the old one only in case: it is the
    /// file itself. Reproduced here with a hard link.
    #[cfg(unix)]
    #[test]
    fn renaming_onto_itself_is_not_a_collision() {
        let dir = tempfile::tempdir().unwrap();
        let from = dir.path().join("note.md");
        let same = dir.path().join("Note.md");
        let other = dir.path().join("Other.md");
        fs::write(&from, "text").unwrap();
        // On a case-insensitive file system "Note.md" already is the file,
        // so there is nothing to link: that is the real case under test.
        if let Err(err) = fs::hard_link(&from, &same) {
            assert_eq!(err.kind(), std::io::ErrorKind::AlreadyExists);
        }
        fs::write(&other, "other").unwrap();
        assert!(same_file(&from, &same));
        assert!(!same_file(&from, &other));
        // Taken by another file: refused, both untouched.
        assert!(!rename_file(&from, &other).unwrap());
        assert_eq!(fs::read_to_string(&other).unwrap(), "other");
        assert_eq!(fs::read_to_string(&from).unwrap(), "text");
        // "Taken" by itself: goes through.
        assert!(rename_file(&from, &same).unwrap());
        assert_eq!(fs::read_to_string(&same).unwrap(), "text");
        // Free: goes through.
        let free: PathBuf = dir.path().join("Free.md");
        assert!(rename_file(&same, &free).unwrap());
        assert!(free.is_file() && !same.exists());
    }

    #[test]
    fn awkward_titles() {
        let (_dir, vault) = vault();
        let note =
            |title: &str| format!("---\ntitle: {}\n---\n\nBody.\n", serde_json::json!(title));
        write(
            &vault,
            "concepts/tcp-ip.md",
            &note("TCP/IP: \"the\" stack? [draft] #1"),
        );
        write(&vault, "concepts/hugo.md", &note("Hugo Cha\u{301}vez"));
        write(&vault, "concepts/rocket.md", &note("Rockets 🚀 & 日本語"));
        write(&vault, "concepts/dots.md", &note("...and so on..."));
        let long = "Supercalifragilistic ".repeat(20);
        write(&vault, "concepts/long.md", &note(&long));
        // Nothing usable in the title: the file keeps its name.
        write(&vault, "concepts/punct.md", &note("?/#: ..."));
        write(
            &vault,
            "concepts/blank-title.md",
            "---\ntitle: \"  \"\n---\n\nBody.\n",
        );
        // No title anywhere: the file name is the title already.
        write(&vault, "concepts/just-a-file.md", "Body only.\n");
        // The title is the H1 when the frontmatter has none.
        write(&vault, "concepts/h1.md", "# From the heading\n\nBody.\n");
        write(
            &vault,
            "concepts/Linker.md",
            "# Linker\n\n[[tcp-ip]] [[TCP/IP: \"the\" stack? draft]] [[hugo]] [[Hugo Chávez]] [[rocket|🚀]] [[long]] [[punct]] [[h1]]\n",
        );

        let (report, _) = migrate(&vault).unwrap();
        assert!(report.conflicts.is_empty(), "{:?}", report.conflicts);
        let long_name = note_file_name(&long).unwrap();
        assert_eq!(long_name.chars().count(), 120);
        let mut expected = vec![
            "concepts/From the heading.md".to_string(),
            "concepts/Hugo Ch\u{e1}vez.md".into(),
            "concepts/Linker.md".into(),
            "concepts/Rockets 🚀 & 日本語.md".into(),
            "concepts/TCP IP the stack draft 1.md".into(),
            "concepts/and so on.md".into(),
            "concepts/blank-title.md".into(),
            "concepts/just-a-file.md".into(),
            "concepts/punct.md".into(),
            format!("concepts/{long_name}.md"),
        ];
        expected.sort();
        assert_eq!(files(&vault), expected);
        // The title itself is untouched.
        assert!(read(&vault, "concepts/TCP IP the stack draft 1.md")
            .contains("title: \"TCP/IP: \\\"the\\\" stack? [draft] #1\""));
        assert_eq!(
            read(&vault, "concepts/Linker.md"),
            format!(
                "# Linker\n\n[[TCP IP the stack draft 1|tcp-ip]] [[TCP/IP: \"the\" stack? draft]] [[Hugo Ch\u{e1}vez|hugo]] [[Hugo Ch\u{e1}vez]] [[Rockets 🚀 & 日本語|🚀]] [[{long_name}|long]] [[punct]] [[From the heading|h1]]\n"
            )
        );
        assert_eq!(
            obsidian_unresolved(&vault),
            [(
                "concepts/Linker".to_string(),
                "TCP/IP: \"the\" stack? draft".to_string()
            )]
        );
        assert_eq!(migrate(&vault).unwrap().0, MigrationReport::default());
    }

    #[test]
    fn notes_sharing_a_file_name_are_linked_by_path() {
        let (_dir, vault) = vault();
        // The owner's own notes, which are never renamed.
        write(&vault, "work/Plan.md", "Work plan.\n");
        write(&vault, "home/Plan.md", "Home plan.\n");
        write(
            &vault,
            "concepts/Index.md",
            "[[work/plan]] [[home/Plan|at home]] [[Plan]]\n",
        );
        let (report, _) = migrate(&vault).unwrap();
        assert_eq!(report.relinked, ["concepts/Index"]);
        // The bare name means the first of them; say so.
        assert_eq!(
            read(&vault, "concepts/Index.md"),
            "[[work/Plan]] [[home/Plan|at home]] [[home/Plan|Plan]]\n"
        );
        assert_eq!(obsidian_unresolved(&vault), []);
        assert_eq!(migrate(&vault).unwrap().0, MigrationReport::default());
    }
}
