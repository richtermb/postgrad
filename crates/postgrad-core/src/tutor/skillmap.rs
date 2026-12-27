//! The skill map block the tutor ends its messages with:
//!
//! ````text
//! ```skillmap
//! {"skills":[{"name":"…","level":3,"note":"concepts/…","focus":true}],"targetLevel":4,"completed":false}
//! ```
//! ````
//!
//! The app shows the map itself, so the block is cut out of the message text,
//! including while the message is still arriving.

use serde_json::Value;

use super::{TutorSkill, MAX_LEVEL};

const FENCE: &str = "```";
const OPENING: &str = "```skillmap";
/// More subskills than the method ever asks for; a bound on what is stored.
const MAX_SKILLS: usize = 40;
const MAX_NAME_CHARS: usize = 120;

/// What a skill map block says. `None` fields were left out by the tutor and
/// keep their previous value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillMap {
    pub skills: Vec<TutorSkill>,
    pub target_level: Option<u8>,
    pub completed: Option<bool>,
}

/// A finished message split into what the user reads and what the app keeps.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Extracted {
    /// The message without any skill map block.
    pub text: String,
    /// The last block of the message: the map, or why it could not be read.
    /// `None` when the message has no block.
    pub map: Option<Result<SkillMap, String>>,
}

/// Whether a (trimmed) line opens a skill map block; returns what follows the
/// opening on the same line.
fn opening(line: &str) -> Option<&str> {
    let rest = line.strip_prefix(FENCE)?.trim_start();
    let head = rest.get(..8)?;
    head.eq_ignore_ascii_case("skillmap").then(|| &rest[8..])
}

/// Cuts every skill map block out of `raw`. Returns the remaining lines and
/// the content of the last block. With `streaming`, a last line that may be
/// the start of a block's opening fence is held back too.
fn scan(raw: &str, streaming: bool) -> (String, Option<String>) {
    let lines: Vec<&str> = raw.split('\n').collect();
    let mut kept: Vec<&str> = Vec::new();
    let mut last_block: Option<String> = None;
    let mut block = String::new();
    let mut in_block = false;
    // Inside an ordinary fenced code block, where ``` closes it.
    let mut in_code = false;
    for (i, line) in lines.iter().enumerate() {
        let trimmed = line.trim();
        if in_block {
            if trimmed.starts_with(FENCE) {
                in_block = false;
                last_block = Some(std::mem::take(&mut block));
            } else {
                block.push_str(line);
                block.push('\n');
            }
            continue;
        }
        if !in_code {
            if let Some(rest) = opening(trimmed) {
                // Usually the JSON is on the following lines; tolerate it on
                // the opening line, closing fence included.
                match rest.trim().strip_suffix(FENCE) {
                    Some(inline) if !rest.trim().is_empty() => {
                        last_block = Some(inline.to_string());
                    }
                    _ => {
                        in_block = true;
                        block = format!("{rest}\n");
                    }
                }
                continue;
            }
            let is_last = i + 1 == lines.len();
            if streaming
                && is_last
                && !trimmed.is_empty()
                && OPENING.starts_with(&trimmed.to_ascii_lowercase())
            {
                // "`", "```", "```skil": cannot tell yet; never show half an
                // opening fence.
                continue;
            }
        }
        if trimmed.starts_with(FENCE) {
            in_code = !in_code;
        }
        kept.push(line);
    }
    if in_block {
        // The message ended (or has not got further than) inside the block.
        last_block = Some(block);
    }
    (kept.join("\n"), last_block)
}

/// The part of a message that is still arriving that may be shown: no skill
/// map block, whole or partial.
pub fn visible(raw: &str) -> String {
    scan(raw, true).0.trim().to_string()
}

/// Splits a finished message into its text and its skill map.
pub fn extract(raw: &str) -> Extracted {
    let (text, block) = scan(raw, false);
    Extracted {
        text: text.trim().to_string(),
        map: block.map(|block| parse(&block)),
    }
}

fn clean_note(value: &Value) -> Option<String> {
    let note = value.as_str()?.trim().replace('\\', "/");
    let note = note.trim_start_matches("./");
    let note = note
        .strip_suffix(".md")
        .or_else(|| note.strip_suffix(".MD"))
        .unwrap_or(note)
        .trim_matches('/');
    (!note.is_empty()).then(|| note.to_string())
}

fn level(value: &Value) -> Option<u8> {
    let number = value
        .as_f64()
        .or_else(|| value.as_str().and_then(|text| text.trim().parse().ok()))?;
    number
        .is_finite()
        .then(|| number.clamp(0.0, f64::from(MAX_LEVEL)) as u8)
}

/// Reads the JSON of a skill map block. Lenient about what a model may get
/// slightly wrong (a level out of range, `.md` on a note id, a missing
/// `focus`), strict about what would make the map meaningless.
pub fn parse(block: &str) -> Result<SkillMap, String> {
    let value: Value = serde_json::from_str(block.trim()).map_err(|err| err.to_string())?;
    let skills = value["skills"]
        .as_array()
        .ok_or_else(|| "no \"skills\" array".to_string())?;
    let mut parsed = Vec::new();
    for skill in skills.iter().take(MAX_SKILLS) {
        let name: String = skill["name"]
            .as_str()
            .map(|name| name.split_whitespace().collect::<Vec<_>>().join(" "))
            .filter(|name| !name.is_empty())
            .ok_or_else(|| "a skill has no name".to_string())?
            .chars()
            .take(MAX_NAME_CHARS)
            .collect();
        let level = level(&skill["level"]).ok_or_else(|| format!("skill {name:?} has no level"))?;
        parsed.push(TutorSkill {
            name,
            level,
            note: clean_note(&skill["note"]),
            focus: skill["focus"].as_bool().unwrap_or(false),
        });
    }
    Ok(SkillMap {
        skills: parsed,
        target_level: level(&value["targetLevel"]).map(|target| target.max(1)),
        completed: value["completed"].as_bool(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAP: &str = r#"{"skills":[{"name":"Definition","level":2,"note":"concepts/entropy","focus":true},{"name":"Units","level":0,"note":null,"focus":false}],"targetLevel":4,"completed":false}"#;

    fn message(body: &str) -> String {
        format!("Good.\n\nWhy does entropy increase?\n\n```skillmap\n{body}\n```\n")
    }

    #[test]
    fn complete_block_is_parsed_and_removed() {
        let extracted = extract(&message(MAP));
        assert_eq!(extracted.text, "Good.\n\nWhy does entropy increase?");
        let map = extracted.map.unwrap().unwrap();
        assert_eq!(map.skills.len(), 2);
        assert_eq!(
            map.skills[0],
            TutorSkill {
                name: "Definition".into(),
                level: 2,
                note: Some("concepts/entropy".into()),
                focus: true
            }
        );
        assert_eq!(map.skills[1].note, None);
        assert_eq!(map.target_level, Some(4));
        assert_eq!(map.completed, Some(false));
    }

    #[test]
    fn message_without_a_block_is_untouched() {
        let raw = "Predict the output:\n\n```python\nprint(1)\n```\n\nWhat prints?";
        let extracted = extract(raw);
        assert_eq!(extracted.text, raw);
        assert_eq!(extracted.map, None);
        assert_eq!(visible(raw), raw);
    }

    #[test]
    fn nothing_of_the_block_shows_while_it_arrives() {
        let full = message(MAP);
        let shown_at_the_end = "Good.\n\nWhy does entropy increase?";
        // Every prefix of the message, as a stream would deliver it.
        for (end, _) in full.char_indices().chain([(full.len(), ' ')]) {
            let shown = visible(&full[..end]);
            assert!(!shown.contains("```"), "leaked a fence at {end}: {shown:?}");
            assert!(!shown.contains("skills"), "leaked JSON at {end}: {shown:?}");
            assert!(shown_at_the_end.starts_with(&shown), "{shown:?}");
        }
        assert_eq!(visible(&full), shown_at_the_end);
    }

    #[test]
    fn code_blocks_stay_visible_while_streaming() {
        // A closing fence of an ordinary code block is not held back.
        assert_eq!(
            visible("```python\nprint(1)\n```"),
            "```python\nprint(1)\n```"
        );
        // An opening fence that may yet become a skill map is.
        assert_eq!(visible("Text\n```"), "Text");
        assert_eq!(visible("Text\n```py"), "Text\n```py");
        // But a finished message keeps a trailing fence.
        assert_eq!(extract("Text\n```").text, "Text\n```");
        // A skill map inside a code block is an example, not a report.
        let example = "```text\n```skillmap\n{}\n```";
        assert_eq!(extract(example).map, None);
    }

    #[test]
    fn malformed_json_keeps_the_text_and_reports_the_reason() {
        let extracted = extract(&message(r#"{"skills": [{"name": "A", "level": 2,"#));
        assert_eq!(extracted.text, "Good.\n\nWhy does entropy increase?");
        assert!(extracted.map.unwrap().is_err());

        for bad in [
            "not json",
            r#"{"targetLevel":4}"#,
            r#"{"skills":[{"level":2}]}"#,
            r#"{"skills":[{"name":"A"}]}"#,
            r#"{"skills":"none"}"#,
        ] {
            assert!(parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn unterminated_block_at_the_end_is_still_read() {
        let extracted = extract(&format!("Question?\n\n```skillmap\n{MAP}"));
        assert_eq!(extracted.text, "Question?");
        assert_eq!(extracted.map.unwrap().unwrap().skills.len(), 2);
    }

    #[test]
    fn the_last_of_several_blocks_wins_and_all_are_removed() {
        let first = r#"{"skills":[{"name":"A","level":1}]}"#;
        let second = r#"{"skills":[{"name":"A","level":3}],"completed":true}"#;
        let raw =
            format!("One.\n\n```skillmap\n{first}\n```\n\nTwo?\n\n``` SkillMap\n{second}\n```");
        let extracted = extract(&raw);
        assert_eq!(extracted.text, "One.\n\n\nTwo?");
        let map = extracted.map.unwrap().unwrap();
        assert_eq!(map.skills[0].level, 3);
        assert_eq!(map.completed, Some(true));
        assert_eq!(map.target_level, None);
        assert_eq!(visible(&raw), "One.\n\n\nTwo?");
    }

    #[test]
    fn inline_block_and_lenient_values() {
        let raw = r#"Q? ```skillmap {"skills":[]}```"#;
        // Not at the start of a line: left alone.
        assert_eq!(extract(raw).map, None);
        let raw = "Q?\n```skillmap {\"skills\":[{\"name\":\" Bayes   rule \",\"level\":9,\"note\":\"./concepts/Bayes.md\"},{\"name\":\"B\",\"level\":\"3\",\"note\":\"  \"},{\"name\":\"C\",\"level\":-2}],\"targetLevel\":0}```";
        let extracted = extract(raw);
        assert_eq!(extracted.text, "Q?");
        let map = extracted.map.unwrap().unwrap();
        assert_eq!(map.skills[0].name, "Bayes rule");
        assert_eq!(map.skills[0].level, 5);
        assert_eq!(map.skills[0].note.as_deref(), Some("concepts/Bayes"));
        assert!(!map.skills[0].focus);
        assert_eq!((map.skills[1].level, map.skills[1].note.clone()), (3, None));
        assert_eq!(map.skills[2].level, 0);
        assert_eq!(map.target_level, Some(1));
        assert_eq!(map.completed, None);
    }
}
