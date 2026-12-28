//! Note parsing, link resolution, the knowledge graph and search.

use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::path::PathBuf;
use std::sync::OnceLock;

use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use walkdir::WalkDir;

use crate::cards::{parse_cards, ParsedCard};
use crate::error::{Error, Result};
use crate::frontmatter;
use crate::srs::Card;
use crate::vault::{atomic_write, Vault, CONCEPTS_DIR, CONVENTION_FILES, INBOX_DIR, SOURCES_DIR};

pub const SEARCH_LIMIT: usize = 20;
const SNIPPET_CHARS: usize = 160;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NoteKind {
    Concept,
    Source,
    Other,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GraphNode {
    /// Vault-relative path without `.md`, with forward slashes.
    pub id: String,
    pub title: String,
    pub kind: NoteKind,
    pub tags: Vec<String>,
    pub card_count: u32,
    pub due_cards: u32,
    /// Number of distinct notes this one is linked with, in either direction.
    pub degree: u32,
    /// The highest level (0-5) a tutor session records for this note; `None`
    /// when no session's skill map points at it.
    #[serde(default)]
    pub mastery: Option<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GraphEdge {
    pub source: String,
    pub target: String,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Graph {
    pub nodes: Vec<GraphNode>,
    pub edges: Vec<GraphEdge>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NoteRef {
    pub id: String,
    pub title: String,
}

/// Where a note's content was learned from: one entry of the `sources` list
/// in its frontmatter.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NoteSource {
    pub title: String,
    pub url: Option<String>,
    /// Id of the inbox capture that led to it.
    pub capture: Option<String>,
}

/// Reads the `sources` list of a note's frontmatter. Entries are maps with
/// `title`, `url` and `capture`; a bare string is taken as a title (or as
/// the URL, when it is one). Entries with neither a title nor a URL are
/// dropped.
pub fn parse_sources(frontmatter: &Map<String, Value>) -> Vec<NoteSource> {
    let is_url = |text: &str| text.starts_with("http://") || text.starts_with("https://");
    let from_text = |text: &str| {
        let text = text.trim();
        (!text.is_empty()).then(|| NoteSource {
            title: text.to_string(),
            url: is_url(text).then(|| text.to_string()),
            capture: None,
        })
    };
    let entries: Vec<&Value> = match frontmatter.get("sources") {
        Some(Value::Array(items)) => items.iter().collect(),
        Some(other) => vec![other],
        None => Vec::new(),
    };
    let mut sources: Vec<NoteSource> = Vec::new();
    for entry in entries {
        let source = match entry {
            Value::String(text) => from_text(text),
            Value::Object(map) => {
                let url = frontmatter::get_string(map, "url");
                let title = frontmatter::get_string(map, "title")
                    .or_else(|| frontmatter::get_string(map, "name"))
                    .or_else(|| url.clone());
                // `capture` may be a list when one source was captured twice.
                let capture = frontmatter::get_list(map, "capture").into_iter().next();
                title.map(|title| NoteSource {
                    title,
                    url,
                    capture,
                })
            }
            _ => None,
        };
        if let Some(source) = source {
            if !sources.contains(&source) {
                sources.push(source);
            }
        }
    }
    sources
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Note {
    pub id: String,
    pub title: String,
    pub kind: NoteKind,
    /// Absolute path of the Markdown file.
    pub path: String,
    /// Body without the frontmatter block.
    pub markdown: String,
    pub frontmatter: Map<String, Value>,
    /// Where the note's content was learned from (frontmatter `sources`).
    #[serde(default)]
    pub sources: Vec<NoteSource>,
    pub links: Vec<NoteRef>,
    pub backlinks: Vec<NoteRef>,
    pub cards: Vec<Card>,
    /// As [`GraphNode::mastery`].
    #[serde(default)]
    pub mastery: Option<u8>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchHit {
    pub id: String,
    pub title: String,
    pub kind: NoteKind,
    pub snippet: String,
}

/// A `[[link]]` whose target matches no note.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrokenLink {
    pub note_id: String,
    pub target: String,
}

#[derive(Debug, Clone)]
pub struct ParsedNote {
    pub id: String,
    pub title: String,
    pub kind: NoteKind,
    pub path: PathBuf,
    pub body: String,
    pub frontmatter: Map<String, Value>,
    pub tags: Vec<String>,
    pub aliases: Vec<String>,
    /// Link targets as written, in order of first appearance.
    pub link_targets: Vec<String>,
    pub cards: Vec<ParsedCard>,
}

pub(crate) fn wikilink_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\[\[([^\[\]\n]+)\]\]").unwrap())
}

pub(crate) fn mdlink_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\[[^\]\n]*\]\(<?([^)\s>#]+\.md)(?:#[^)\s>]*)?>?\)").unwrap())
}

pub(crate) fn inline_code_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"`[^`\n]*`").unwrap())
}

/// Lines of the body that are not inside a fenced code block.
fn prose_lines(body: &str) -> impl Iterator<Item = &str> {
    let mut in_fence = false;
    body.lines().filter(move |line| {
        let start = line.trim_start();
        if start.starts_with("```") || start.starts_with("~~~") {
            in_fence = !in_fence;
            return false;
        }
        !in_fence
    })
}

/// Extracts link targets: `[[Target]]`, `[[Target|label]]`,
/// `[[Target#heading]]`, and relative Markdown links to `.md` files.
pub fn extract_links(body: &str) -> Vec<String> {
    let mut targets: Vec<String> = Vec::new();
    let mut push = |target: String| {
        if !target.is_empty() && !targets.contains(&target) {
            targets.push(target);
        }
    };
    for line in prose_lines(body) {
        let line = inline_code_re().replace_all(line, "");
        for caps in wikilink_re().captures_iter(&line) {
            let inner = &caps[1];
            let target = inner.split('|').next().unwrap_or_default();
            let target = target.split('#').next().unwrap_or_default();
            push(target.trim().trim_end_matches('\\').trim().to_string());
        }
        for caps in mdlink_re().captures_iter(&line) {
            let href = &caps[1];
            if href.contains("://") {
                continue;
            }
            let decoded = percent_decode(href);
            push(decoded.trim_end_matches(".md").to_string());
        }
    }
    targets
}

/// Whether a line opens or closes a fenced code block.
pub(crate) fn is_fence(line: &str) -> bool {
    let start = line.trim_start();
    start.starts_with("```") || start.starts_with("~~~")
}

/// Decodes `%XX` escapes (as in the address of a Markdown link). Text that
/// does not decode to UTF-8 is returned as it is.
pub(crate) fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = |b: u8| (b as char).to_digit(16);
        match (bytes[i], bytes.get(i + 1), bytes.get(i + 2)) {
            (b'%', Some(&hi), Some(&lo)) if hex(hi).is_some() && hex(lo).is_some() => {
                out.push((hex(hi).unwrap() * 16 + hex(lo).unwrap()) as u8);
                i += 3;
            }
            (byte, _, _) => {
                out.push(byte);
                i += 1;
            }
        }
    }
    String::from_utf8(out).unwrap_or_else(|_| text.to_string())
}

/// The form under which names are compared: NFC, lowercase, trimmed.
pub(crate) fn name_key(name: &str) -> String {
    use unicode_normalization::UnicodeNormalization;
    name.trim().nfc().collect::<String>().to_lowercase()
}

fn first_h1(body: &str) -> Option<String> {
    prose_lines(body)
        .find_map(|line| line.strip_prefix("# "))
        .map(|title| title.trim().trim_end_matches('#').trim().to_string())
        .filter(|title| !title.is_empty())
}

fn kind_of(id: &str) -> NoteKind {
    match id.split('/').next() {
        Some(CONCEPTS_DIR) if id.contains('/') => NoteKind::Concept,
        Some(SOURCES_DIR) if id.contains('/') => NoteKind::Source,
        _ => NoteKind::Other,
    }
}

pub(crate) fn stem_of(id: &str) -> &str {
    id.rsplit('/').next().unwrap_or(id)
}

pub fn parse_note(id: &str, path: PathBuf, text: &str) -> ParsedNote {
    let doc = frontmatter::parse(text);
    let title = frontmatter::get_string(&doc.frontmatter, "title")
        .or_else(|| first_h1(&doc.body))
        .unwrap_or_else(|| stem_of(id).to_string());
    let mut tags: Vec<String> = Vec::new();
    for tag in frontmatter::get_list(&doc.frontmatter, "tags") {
        let tag = tag.trim_start_matches('#').to_string();
        if !tag.is_empty() && !tags.contains(&tag) {
            tags.push(tag);
        }
    }
    let mut aliases = frontmatter::get_list(&doc.frontmatter, "aliases");
    aliases.extend(frontmatter::get_list(&doc.frontmatter, "alias"));
    ParsedNote {
        id: id.to_string(),
        title,
        kind: kind_of(id),
        path,
        link_targets: extract_links(&doc.body),
        cards: parse_cards(id, &doc.body),
        tags,
        aliases,
        frontmatter: doc.frontmatter,
        body: doc.body,
    }
}

/// Collapses `a/./b/../c` style paths into plain ids.
pub(crate) fn normalize_path(path: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    parts.join("/")
}

/// All notes of a vault with their links resolved.
#[derive(Debug, Clone, Default)]
pub struct VaultIndex {
    notes: Vec<ParsedNote>,
    by_id: HashMap<String, usize>,
    /// Lowercased file stems, titles and aliases.
    by_name: HashMap<String, usize>,
    outgoing: Vec<Vec<usize>>,
    incoming: Vec<Vec<usize>>,
    broken: Vec<BrokenLink>,
}

impl VaultIndex {
    /// Reads every note in the vault: all `.md` files outside `inbox/` and
    /// dot-directories, except the agent instruction files.
    pub fn scan(vault: &Vault) -> Result<Self> {
        let mut notes = Vec::new();
        if !vault.root().is_dir() {
            return Ok(Self::default());
        }
        let walker = WalkDir::new(vault.root())
            .into_iter()
            .filter_entry(|entry| {
                if entry.depth() == 0 {
                    return true;
                }
                let name = entry.file_name().to_string_lossy();
                !(name.starts_with('.') || (entry.depth() == 1 && name == INBOX_DIR))
            });
        for entry in walker.filter_map(|entry| entry.ok()) {
            if !entry.file_type().is_file() {
                continue;
            }
            let name = entry.file_name().to_string_lossy();
            if entry.depth() == 1 && CONVENTION_FILES.contains(&name.as_ref()) {
                continue;
            }
            let Some(id) = vault.note_id(entry.path()) else {
                continue;
            };
            // Unreadable or non-UTF-8 files are skipped rather than failing
            // the whole scan.
            let Ok(text) = fs::read_to_string(entry.path()) else {
                continue;
            };
            notes.push(parse_note(&id, entry.path().to_path_buf(), &text));
        }
        Ok(Self::from_notes(notes))
    }

    pub fn from_notes(mut notes: Vec<ParsedNote>) -> Self {
        notes.sort_by(|a, b| a.id.cmp(&b.id));
        let mut by_id = HashMap::new();
        let mut by_name: HashMap<String, usize> = HashMap::new();
        for (i, note) in notes.iter().enumerate() {
            by_id.insert(name_key(&note.id), i);
        }
        // Precedence: file name, then title, then alias. Within one level,
        // concepts win over sources, which win over other notes.
        let mut order: Vec<usize> = (0..notes.len()).collect();
        order.sort_by_key(|&i| match notes[i].kind {
            NoteKind::Concept => 0,
            NoteKind::Source => 1,
            NoteKind::Other => 2,
        });
        for pass in 0..3 {
            for &i in &order {
                let note = &notes[i];
                let names: Vec<&str> = match pass {
                    0 => vec![stem_of(&note.id)],
                    1 => vec![note.title.as_str()],
                    _ => note.aliases.iter().map(String::as_str).collect(),
                };
                for name in names {
                    let key = name_key(name);
                    if !key.is_empty() {
                        by_name.entry(key).or_insert(i);
                    }
                }
            }
        }

        let mut index = Self {
            outgoing: vec![Vec::new(); notes.len()],
            incoming: vec![Vec::new(); notes.len()],
            notes,
            by_id,
            by_name,
            broken: Vec::new(),
        };
        for i in 0..index.notes.len() {
            for target in index.notes[i].link_targets.clone() {
                match index.resolve(&target, &index.notes[i].id) {
                    Some(j) if j == i => {}
                    Some(j) => {
                        if !index.outgoing[i].contains(&j) {
                            index.outgoing[i].push(j);
                            index.incoming[j].push(i);
                        }
                    }
                    None => index.broken.push(BrokenLink {
                        note_id: index.notes[i].id.clone(),
                        target,
                    }),
                }
            }
        }
        index
    }

    /// A name with no path in it, as a file stem, title or alias. Links
    /// are often written with hyphens for spaces or the other way round.
    fn by_name(&self, name: &str) -> Option<usize> {
        self.by_name
            .get(name)
            .or_else(|| self.by_name.get(&name.replace('-', " ")))
            .or_else(|| self.by_name.get(&name.replace(' ', "-")))
            .copied()
    }

    /// Resolves a link target written in note `from_id`.
    fn resolve(&self, target: &str, from_id: &str) -> Option<usize> {
        let target = target.trim().replace('\\', "/");
        let target = target
            .strip_suffix(".md")
            .or_else(|| target.strip_suffix(".MD"))
            .unwrap_or(&target);
        let lower = name_key(target);
        if lower.contains('/') {
            let dir = from_id.rsplit_once('/').map(|(dir, _)| dir).unwrap_or("");
            let relative = normalize_path(&format!("{}/{}", name_key(dir), lower));
            let absolute = normalize_path(&lower);
            return self
                .by_id
                .get(&absolute)
                .or_else(|| self.by_id.get(&relative))
                .copied()
                // The note may have been renamed since: its old file name
                // is one of its aliases.
                .or_else(|| self.by_name(stem_of(&absolute)));
        }
        self.by_name(&lower)
    }

    /// The note a `[[link]]` or relative Markdown link written in note
    /// `from_id` leads to: by path, file name, title or alias, ignoring
    /// case.
    pub fn resolve_link(&self, target: &str, from_id: &str) -> Option<&ParsedNote> {
        self.resolve(target, from_id).map(|i| &self.notes[i])
    }

    pub fn notes(&self) -> &[ParsedNote] {
        &self.notes
    }

    /// The note with exactly this id (ignoring case and a `.md` suffix).
    pub fn get(&self, id: &str) -> Option<&ParsedNote> {
        self.by_id
            .get(&name_key(id.trim().trim_end_matches(".md")))
            .map(|&i| &self.notes[i])
    }

    /// The note a reference written by an agent or a person, or stored by
    /// an earlier version, means: an id (with or without `.md`), else a
    /// `[[wikilink]]`, title, alias or file name. An id whose file was
    /// renamed still finds the note, through the alias the rename left.
    pub fn find(&self, reference: &str) -> Option<&ParsedNote> {
        let reference = reference
            .trim()
            .trim_start_matches("[[")
            .trim_end_matches("]]")
            .trim()
            .trim_start_matches("./");
        // `[[Target#Heading|label]]`
        let reference = reference.split(['|', '#']).next().unwrap_or_default();
        let reference = reference.trim().trim_end_matches('\\').trim();
        self.get(reference)
            .or_else(|| self.resolve(reference, "").map(|i| &self.notes[i]))
    }

    pub fn broken_links(&self) -> &[BrokenLink] {
        &self.broken
    }

    /// Builds the graph. `card_counts` maps note id to `(cards, due cards)`.
    pub fn graph(&self, card_counts: &HashMap<String, (u32, u32)>) -> Graph {
        let mut pairs: BTreeSet<(usize, usize)> = BTreeSet::new();
        let mut edges = Vec::new();
        let mut neighbours: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); self.notes.len()];
        for (i, targets) in self.outgoing.iter().enumerate() {
            for &j in targets {
                neighbours[i].insert(j);
                neighbours[j].insert(i);
                // One edge per pair of notes, even when they link each other.
                if pairs.insert((i.min(j), i.max(j))) {
                    edges.push(GraphEdge {
                        source: self.notes[i].id.clone(),
                        target: self.notes[j].id.clone(),
                    });
                }
            }
        }
        let nodes = self
            .notes
            .iter()
            .enumerate()
            .map(|(i, note)| {
                let (card_count, due_cards) = card_counts.get(&note.id).copied().unwrap_or((0, 0));
                GraphNode {
                    id: note.id.clone(),
                    title: note.title.clone(),
                    kind: note.kind,
                    tags: note.tags.clone(),
                    card_count,
                    due_cards,
                    degree: neighbours[i].len() as u32,
                    mastery: None,
                }
            })
            .collect();
        Graph { nodes, edges }
    }

    fn refs(&self, indices: &[usize]) -> Vec<NoteRef> {
        let mut refs: Vec<NoteRef> = indices
            .iter()
            .map(|&i| NoteRef {
                id: self.notes[i].id.clone(),
                title: self.notes[i].title.clone(),
            })
            .collect();
        refs.sort_by(|a, b| a.title.to_lowercase().cmp(&b.title.to_lowercase()));
        refs
    }

    /// Full note with links and backlinks. The caller supplies the note's
    /// cards with their schedule.
    pub fn note(&self, id: &str, cards: Vec<Card>) -> Result<Note> {
        let &i = self
            .by_id
            .get(&name_key(id.trim().trim_end_matches(".md")))
            .ok_or_else(|| Error::NotFound(format!("note {id}")))?;
        let note = &self.notes[i];
        Ok(Note {
            id: note.id.clone(),
            title: note.title.clone(),
            kind: note.kind,
            path: note.path.to_string_lossy().into_owned(),
            markdown: note.body.clone(),
            frontmatter: note.frontmatter.clone(),
            sources: parse_sources(&note.frontmatter),
            links: self.refs(&self.outgoing[i]),
            backlinks: self.refs(&self.incoming[i]),
            cards,
            mastery: None,
        })
    }

    /// Case-insensitive search over titles, aliases and bodies. Title matches
    /// rank above body matches. Every word of the query has to occur.
    pub fn search(&self, query: &str) -> Vec<SearchHit> {
        let query = query.trim().to_lowercase();
        let terms: Vec<&str> = query.split_whitespace().collect();
        if terms.is_empty() {
            return Vec::new();
        }
        let mut scored: Vec<(u32, &ParsedNote, String)> = Vec::new();
        for note in &self.notes {
            let title = note.title.to_lowercase();
            let names = format!("{title}\n{}", note.aliases.join("\n").to_lowercase());
            let body = note.body.to_lowercase();
            if !terms.iter().all(|t| names.contains(t) || body.contains(t)) {
                continue;
            }
            let mut score = 0;
            if title == query {
                score += 1000;
            } else if title.starts_with(&query) {
                score += 600;
            } else if title.contains(&query) {
                score += 400;
            } else if names.contains(&query) {
                score += 300;
            }
            for term in &terms {
                if title.contains(term) {
                    score += 100;
                } else if names.contains(term) {
                    score += 60;
                }
                score += body.matches(term).count().min(10) as u32;
            }
            if body.contains(&query) {
                score += 20;
            }
            let needle = if body.contains(&query) {
                &query
            } else {
                terms[0]
            };
            scored.push((score, note, snippet(&note.body, needle)));
        }
        scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.title.cmp(&b.1.title)));
        scored
            .into_iter()
            .take(SEARCH_LIMIT)
            .map(|(_, note, snippet)| SearchHit {
                id: note.id.clone(),
                title: note.title.clone(),
                kind: note.kind,
                snippet,
            })
            .collect()
    }
}

/// Whether a note's frontmatter asks for the note to be removed
/// (`trash: true`).
fn marked_for_trash(frontmatter: &Map<String, Value>) -> bool {
    match frontmatter.get("trash") {
        Some(Value::Bool(flag)) => *flag,
        Some(Value::String(text)) => {
            matches!(text.trim().to_ascii_lowercase().as_str(), "true" | "yes")
        }
        _ => false,
    }
}

/// The text of a note without the `trash:` line of its frontmatter, so that
/// a note moved back out of the trash stays where it is put.
fn without_trash_flag(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    // 0 before the frontmatter, 1 inside it, 2 after it.
    let mut part = 0;
    for line in text.split_inclusive('\n') {
        let trimmed = line.trim_end();
        match part {
            0 if trimmed.trim_start_matches('\u{feff}') == "---" => part = 1,
            0 => part = 2,
            1 if trimmed == "---" || trimmed == "..." => part = 2,
            1 if line.starts_with("trash:") => continue,
            _ => {}
        }
        out.push_str(line);
    }
    out
}

/// Moves a note's file into `.trash/`, keeping its path below the vault and
/// never overwriting what is already there. `text` is what the file in the
/// trash is to contain. Returns the vault-relative path it got.
pub(crate) fn move_to_trash(vault: &Vault, note: &ParsedNote, text: &str) -> Result<String> {
    let mut rel = format!("{}.md", note.id);
    let mut n = 1;
    while vault.trash_dir().join(&rel).exists() {
        n += 1;
        rel = format!("{}-{n}.md", note.id);
    }
    atomic_write(&vault.trash_dir().join(&rel), text.as_bytes())?;
    fs::remove_file(&note.path)?;
    Ok(format!("{}/{rel}", crate::vault::TRASH_DIR))
}

/// Moves every note whose frontmatter says `trash: true` into `.trash/`
/// (keeping its path below the vault, and never overwriting what is already
/// there). This is how an agent removes a note: it has no way to delete a
/// file. Returns the ids of the notes that were moved.
pub fn sweep_trash(vault: &Vault) -> Result<Vec<String>> {
    let mut moved = Vec::new();
    for note in VaultIndex::scan(vault)?.notes() {
        if !marked_for_trash(&note.frontmatter) {
            continue;
        }
        let Ok(text) = fs::read_to_string(&note.path) else {
            continue;
        };
        move_to_trash(vault, note, &without_trash_flag(&text))?;
        moved.push(note.id.clone());
    }
    Ok(moved)
}

/// A one-line excerpt of the body around the first occurrence of `needle`
/// (lowercase), or the start of the body when it does not occur.
fn snippet(body: &str, needle: &str) -> String {
    let flat: Vec<char> = body
        .lines()
        .filter(|line| !line.starts_with("# "))
        .flat_map(|line| line.split_whitespace())
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .collect();
    let lower: Vec<char> = flat.iter().flat_map(|c| c.to_lowercase().next()).collect();
    let needle: Vec<char> = needle.chars().collect();
    let hit = if needle.is_empty() || lower.len() != flat.len() {
        None
    } else {
        lower.windows(needle.len()).position(|w| w == needle)
    };
    let start = match hit {
        Some(pos) => {
            let from = pos.saturating_sub(SNIPPET_CHARS / 3);
            // Start at a word boundary when there is one nearby.
            (from..pos)
                .find(|&i| i == 0 || flat[i - 1] == ' ')
                .unwrap_or(from)
        }
        None => 0,
    };
    let end = (start + SNIPPET_CHARS).min(flat.len());
    let mut out = String::new();
    if start > 0 {
        out.push('…');
    }
    out.extend(&flat[start..end]);
    if end < flat.len() {
        out.push('…');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(vault: &Vault, rel: &str, text: &str) {
        let path = vault.root().join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn sample() -> (tempfile::TempDir, Vault) {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::new(dir.path());
        vault.init().unwrap();
        write(
            &vault,
            "concepts/shannon-entropy.md",
            "---\ntitle: Shannon entropy\naliases: [Information entropy, H(X)]\ntags: [information-theory, '#probability']\n---\n\n# Shannon entropy\n\nMeasures uncertainty. See [[Bit|bits]], [[cross-entropy#Definition]] and [[Missing concept]].\nCode: `[[not a link]]`\n\n```\n[[also not a link]]\n```\n\n## Flashcards\n\nQ: What does Shannon entropy measure?\nA: Uncertainty.\n",
        );
        write(
            &vault,
            "concepts/cross-entropy.md",
            "# Cross-entropy\n\nBuilds on [[Information Entropy]] and [[shannon entropy]]. Self link [[Cross-entropy]].\n",
        );
        write(
            &vault,
            "concepts/bit.md",
            "---\ntitle: Bit\n---\nThe unit of information. Related: [[H(X)]].\n",
        );
        write(
            &vault,
            "sources/a-mathematical-theory.md",
            "---\ntitle: A Mathematical Theory of Communication\ncapture: 20260101T000000-aaaaaaaa\nurl: https://example.org/x\n---\nIntroduced [[Shannon entropy]] and the [bit](../concepts/bit.md). External [site](https://e.org/x.md).\n",
        );
        write(
            &vault,
            "journal/2026-01-01.md",
            "Read about [[concepts/bit]] today.\n",
        );
        write(
            &vault,
            "inbox/20260101T000000-aaaaaaaa.md",
            "---\nid: x\n---\n[[Bit]]\n",
        );
        write(&vault, ".obsidian/notes.md", "[[Bit]]");
        write(&vault, ".postgrad/whatever.md", "[[Bit]]");
        (dir, vault)
    }

    #[test]
    fn scan_finds_notes_and_skips_inbox_dotdirs_and_instruction_files() {
        let (_dir, vault) = sample();
        let index = VaultIndex::scan(&vault).unwrap();
        let ids: Vec<&str> = index.notes().iter().map(|n| n.id.as_str()).collect();
        assert_eq!(
            ids,
            [
                "concepts/bit",
                "concepts/cross-entropy",
                "concepts/shannon-entropy",
                "journal/2026-01-01",
                "sources/a-mathematical-theory",
            ]
        );
        assert!(VaultIndex::scan(&Vault::new("/nonexistent/vault"))
            .unwrap()
            .notes()
            .is_empty());
    }

    #[test]
    fn titles_kinds_tags() {
        let (_dir, vault) = sample();
        let index = VaultIndex::scan(&vault).unwrap();
        let entropy = index.get("concepts/shannon-entropy").unwrap();
        assert_eq!(entropy.title, "Shannon entropy");
        assert_eq!(entropy.kind, NoteKind::Concept);
        assert_eq!(entropy.tags, ["information-theory", "probability"]);
        assert_eq!(entropy.cards.len(), 1);
        // H1 fallback, then file name fallback.
        assert_eq!(
            index.get("concepts/cross-entropy").unwrap().title,
            "Cross-entropy"
        );
        assert_eq!(index.get("journal/2026-01-01").unwrap().title, "2026-01-01");
        assert_eq!(
            index.get("journal/2026-01-01").unwrap().kind,
            NoteKind::Other
        );
        assert_eq!(
            index.get("sources/a-mathematical-theory").unwrap().kind,
            NoteKind::Source
        );
        // Lookup is case-insensitive and tolerates the extension.
        assert!(index.get("Concepts/Bit.md").is_some());
    }

    #[test]
    fn link_extraction_forms() {
        let links = extract_links(
            "[[A]] [[B|label]] [[C#Heading]] [[D#H|l]] [[ E ]] [[A]] [[#local]] ![[Embed]] | [[T\\|x]] |\n[md](notes/f.md) [md2](<g%20h.md#sec>) [web](https://x.org/y.md) `[[code]]`",
        );
        assert_eq!(
            links,
            ["A", "B", "C", "D", "E", "Embed", "T", "notes/f", "g h"]
        );
    }

    #[test]
    fn links_resolve_by_stem_title_alias_and_path() {
        let (_dir, vault) = sample();
        let index = VaultIndex::scan(&vault).unwrap();
        let note = |id: &str| index.note(id, Vec::new()).unwrap();
        let ids = |refs: &[NoteRef]| refs.iter().map(|r| r.id.clone()).collect::<Vec<_>>();

        let entropy = note("concepts/shannon-entropy");
        assert_eq!(
            ids(&entropy.links),
            ["concepts/bit", "concepts/cross-entropy"]
        );
        assert_eq!(
            ids(&entropy.backlinks),
            [
                "sources/a-mathematical-theory",
                "concepts/bit",
                "concepts/cross-entropy"
            ]
        );
        assert_eq!(entropy.links[0].title, "Bit");

        // Alias + title (case-insensitive) collapse into one link; self links vanish.
        assert_eq!(
            ids(&note("concepts/cross-entropy").links),
            ["concepts/shannon-entropy"]
        );
        // Relative Markdown link and wikilink by title.
        assert_eq!(
            ids(&note("sources/a-mathematical-theory").links),
            ["concepts/bit", "concepts/shannon-entropy"]
        );
        // Path-style wikilink.
        assert_eq!(ids(&note("journal/2026-01-01").links), ["concepts/bit"]);

        assert_eq!(
            index.broken_links(),
            [BrokenLink {
                note_id: "concepts/shannon-entropy".into(),
                target: "Missing concept".into()
            }]
        );
        assert!(matches!(
            index.note("concepts/nope", Vec::new()),
            Err(Error::NotFound(_))
        ));
    }

    #[test]
    fn slug_and_spaced_forms_are_interchangeable() {
        let notes = vec![
            parse_note(
                "concepts/kl-divergence",
                PathBuf::from("/v/concepts/kl-divergence.md"),
                "# Kullback–Leibler divergence\n",
            ),
            parse_note(
                "concepts/a",
                PathBuf::from("/v/concepts/a.md"),
                "[[KL divergence]] [[kl-divergence]] [[Kullback–Leibler Divergence]]",
            ),
        ];
        let index = VaultIndex::from_notes(notes);
        assert!(index.broken_links().is_empty());
        assert_eq!(index.note("concepts/a", vec![]).unwrap().links.len(), 1);
    }

    #[test]
    fn concept_wins_name_clash_with_source() {
        let notes = vec![
            parse_note(
                "sources/entropy",
                PathBuf::from("/v/sources/entropy.md"),
                "# Entropy (article)\n",
            ),
            parse_note(
                "concepts/entropy",
                PathBuf::from("/v/concepts/entropy.md"),
                "# Entropy\n",
            ),
            parse_note(
                "x",
                PathBuf::from("/v/x.md"),
                "[[entropy]] and [[sources/entropy]]",
            ),
        ];
        let index = VaultIndex::from_notes(notes);
        let links = index.note("x", vec![]).unwrap().links;
        assert_eq!(links.len(), 2);
        assert_eq!(links[0].id, "concepts/entropy");
    }

    #[test]
    fn graph_nodes_edges_and_degrees() {
        let (_dir, vault) = sample();
        let index = VaultIndex::scan(&vault).unwrap();
        let mut counts = HashMap::new();
        counts.insert("concepts/shannon-entropy".to_string(), (1, 1));
        let graph = index.graph(&counts);
        assert_eq!(graph.nodes.len(), 5);
        let node = |id: &str| graph.nodes.iter().find(|n| n.id == id).unwrap();
        assert_eq!(node("concepts/shannon-entropy").degree, 3);
        assert_eq!(node("concepts/shannon-entropy").card_count, 1);
        assert_eq!(node("concepts/shannon-entropy").due_cards, 1);
        assert_eq!(node("concepts/bit").degree, 3);
        assert_eq!(node("journal/2026-01-01").degree, 1);
        assert_eq!(node("concepts/bit").card_count, 0);
        // bit<->entropy and cross<->entropy are mutual but appear once.
        assert_eq!(graph.edges.len(), 5);
        for edge in &graph.edges {
            assert!(graph.nodes.iter().any(|n| n.id == edge.source));
            assert!(graph.nodes.iter().any(|n| n.id == edge.target));
            assert_ne!(edge.source, edge.target);
        }

        let json = serde_json::to_value(&graph).unwrap();
        let first = &json["nodes"][0];
        assert_eq!(first["id"], "concepts/bit");
        assert_eq!(first["kind"], "concept");
        assert!(first["cardCount"].is_number() && first["dueCards"].is_number());
        assert!(first["mastery"].is_null());
        assert!(first.as_object().unwrap().contains_key("mastery"));
        assert!(json["edges"][0]["source"].is_string());
    }

    #[test]
    fn note_json_contract() {
        let (_dir, vault) = sample();
        let index = VaultIndex::scan(&vault).unwrap();
        let note = index
            .note("sources/a-mathematical-theory", Vec::new())
            .unwrap();
        assert!(!note.markdown.contains("capture:"));
        let json = serde_json::to_value(&note).unwrap();
        assert_eq!(json["kind"], "source");
        assert_eq!(json["frontmatter"]["url"], "https://example.org/x");
        assert!(json["path"]
            .as_str()
            .unwrap()
            .ends_with("sources/a-mathematical-theory.md"));
        assert!(std::path::Path::new(json["path"].as_str().unwrap()).is_absolute());
        assert_eq!(json["links"][0]["title"], "Bit");
        assert!(json["backlinks"].is_array() && json["cards"].is_array());
        assert!(json.as_object().unwrap().contains_key("mastery") && json["mastery"].is_null());
        assert!(json["markdown"].as_str().unwrap().starts_with("Introduced"));
    }

    #[test]
    fn search_ranks_title_over_body() {
        let (_dir, vault) = sample();
        let index = VaultIndex::scan(&vault).unwrap();
        let hits = index.search("entropy");
        let ids: Vec<&str> = hits.iter().map(|h| h.id.as_str()).collect();
        assert_eq!(
            ids,
            [
                "concepts/cross-entropy",
                "concepts/shannon-entropy",
                "sources/a-mathematical-theory"
            ]
        );
        assert!(hits[2].snippet.to_lowercase().contains("entropy"));

        // Exact title beats prefix; aliases count; case-insensitive.
        assert_eq!(index.search("BIT")[0].id, "concepts/bit");
        assert_eq!(
            index.search("information entropy")[0].id,
            "concepts/shannon-entropy"
        );
        // All words must match somewhere.
        assert_eq!(index.search("unit information").len(), 1);
        assert!(index.search("entropy zebra").is_empty());
        assert!(index.search("   ").is_empty());
        let json = serde_json::to_value(&hits[0]).unwrap();
        assert!(json["snippet"].is_string() && json["kind"] == "concept");
    }

    #[test]
    fn search_is_capped_and_snippets_are_windowed() {
        let notes: Vec<ParsedNote> = (0..30)
            .map(|i| {
                let body = format!(
                    "# N{i}\n\n{} needle é {}",
                    "padding ".repeat(60),
                    "tail ".repeat(60)
                );
                parse_note(
                    &format!("concepts/n{i}"),
                    PathBuf::from(format!("/v/concepts/n{i}.md")),
                    &body,
                )
            })
            .collect();
        let index = VaultIndex::from_notes(notes);
        let hits = index.search("needle");
        assert_eq!(hits.len(), SEARCH_LIMIT);
        let snippet = &hits[0].snippet;
        assert!(snippet.contains("needle é"));
        assert!(snippet.starts_with('…') && snippet.ends_with('…'));
        assert!(snippet.chars().count() <= SNIPPET_CHARS + 2);
        assert!(!snippet.contains('\n') && !snippet.contains("# N"));
    }

    #[test]
    fn sources_are_read_from_frontmatter_in_every_shape() {
        let (_dir, vault) = sample();
        write(
            &vault,
            "concepts/hugo-chavez.md",
            "---\ntitle: Hugo Chávez\nsources:\n  - title: \"Hugo Chávez — Wikipedia\"\n    url: https://en.wikipedia.org/wiki/Hugo_Ch%C3%A1vez\n    capture: 20260101T000000-0000000001\n  - title: A biography\n  - Lecture notes\n  - https://example.org/page\n  - url: https://example.org/only-url\n  - capture: [c1, c2]\n  - 42\n---\n\n# Hugo Chávez\n",
        );
        let index = VaultIndex::scan(&vault).unwrap();
        let note = index.note("concepts/hugo-chavez", Vec::new()).unwrap();
        let json = serde_json::to_value(&note).unwrap();
        assert_eq!(
            json["sources"],
            serde_json::json!([
                {
                    "title": "Hugo Chávez — Wikipedia",
                    "url": "https://en.wikipedia.org/wiki/Hugo_Ch%C3%A1vez",
                    "capture": "20260101T000000-0000000001"
                },
                { "title": "A biography", "url": null, "capture": null },
                { "title": "Lecture notes", "url": null, "capture": null },
                {
                    "title": "https://example.org/page",
                    "url": "https://example.org/page",
                    "capture": null
                },
                {
                    "title": "https://example.org/only-url",
                    "url": "https://example.org/only-url",
                    "capture": null
                }
            ])
        );
        // No `sources`, or a single string.
        let bit = index.note("concepts/bit", Vec::new()).unwrap();
        assert!(bit.sources.is_empty());
        assert_eq!(
            serde_json::to_value(&bit).unwrap()["sources"],
            serde_json::json!([])
        );
        let doc = frontmatter::parse("---\nsources: Some book\n---\n");
        assert_eq!(parse_sources(&doc.frontmatter)[0].title, "Some book");
    }

    #[test]
    fn find_accepts_ids_wikilinks_titles_and_aliases() {
        let (_dir, vault) = sample();
        let index = VaultIndex::scan(&vault).unwrap();
        for reference in [
            "concepts/shannon-entropy",
            "Concepts/Shannon-Entropy.md",
            "./concepts/shannon-entropy.md",
            "[[Shannon entropy]]",
            "Information entropy",
            "shannon-entropy",
        ] {
            assert_eq!(
                index.find(reference).map(|n| n.id.as_str()),
                Some("concepts/shannon-entropy"),
                "{reference}"
            );
        }
        assert!(index.find("concepts/nope").is_none());
        assert!(index.find("").is_none());
    }

    #[test]
    fn notes_marked_trash_are_moved_out_of_the_graph_and_kept() {
        let (_dir, vault) = sample();
        write(
            &vault,
            "concepts/dup.md",
            "---\ntitle: Dup\ntrash: true\ntags: [x]\n---\n\n# Dup\n\ntrash: true stays in the body\n",
        );
        write(&vault, "sources/old.md", "---\ntrash: \"yes\"\n---\nOld.\n");
        write(
            &vault,
            "concepts/keep.md",
            "---\ntrash: false\n---\nKeep.\n",
        );
        write(&vault, "concepts/body-only.md", "trash: true\n");
        // Something is already in the trash under the same name.
        write(&vault, ".trash/concepts/dup.md", "earlier\n");

        let moved = sweep_trash(&vault).unwrap();
        assert_eq!(moved, ["concepts/dup", "sources/old"]);
        assert!(!vault.root().join("concepts/dup.md").exists());
        assert!(!vault.root().join("sources/old.md").exists());
        assert_eq!(
            fs::read_to_string(vault.root().join(".trash/concepts/dup.md")).unwrap(),
            "earlier\n"
        );
        assert_eq!(
            fs::read_to_string(vault.root().join(".trash/concepts/dup-2.md")).unwrap(),
            "---\ntitle: Dup\ntags: [x]\n---\n\n# Dup\n\ntrash: true stays in the body\n"
        );
        assert!(vault.root().join(".trash/sources/old.md").is_file());

        let index = VaultIndex::scan(&vault).unwrap();
        assert!(index.get("concepts/dup").is_none());
        assert!(index.get("concepts/keep").is_some());
        assert!(index.get("concepts/body-only").is_some());
        // Nothing in the trash is a note, and a second sweep moves nothing.
        assert!(index.notes().iter().all(|n| !n.id.starts_with(".trash")));
        assert!(sweep_trash(&vault).unwrap().is_empty());
    }
}
