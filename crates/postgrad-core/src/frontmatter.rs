//! YAML frontmatter reading and writing.
//!
//! Notes are written by an LLM, so parsing is deliberately forgiving: proper
//! YAML first, then a line-based `key: value` fallback when the YAML is
//! invalid (the classic case being an unquoted title containing a colon).

use serde_json::{Map, Value};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Document {
    pub frontmatter: Map<String, Value>,
    /// Everything after the frontmatter block, leading blank lines removed.
    pub body: String,
}

pub fn parse(text: &str) -> Document {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let Some((yaml, body)) = split(text) else {
        return Document {
            frontmatter: Map::new(),
            body: text.to_string(),
        };
    };
    let frontmatter = parse_yaml(yaml).unwrap_or_else(|| parse_loose(yaml));
    Document {
        frontmatter,
        body: body.trim_start_matches(['\n', '\r']).to_string(),
    }
}

/// Splits `---\n<yaml>\n---\n<body>` into its two parts.
fn split(text: &str) -> Option<(&str, &str)> {
    let mut lines = text.split_inclusive('\n');
    let first = lines.next()?;
    if first.trim_end() != "---" {
        return None;
    }
    let mut offset = first.len();
    let yaml_start = offset;
    for line in lines {
        let trimmed = line.trim_end();
        if trimmed == "---" || trimmed == "..." {
            return Some((&text[yaml_start..offset], &text[offset + line.len()..]));
        }
        offset += line.len();
    }
    None
}

fn parse_yaml(yaml: &str) -> Option<Map<String, Value>> {
    if yaml.trim().is_empty() {
        return Some(Map::new());
    }
    let value: serde_yaml::Value = serde_yaml::from_str(yaml).ok()?;
    match serde_json::to_value(value).ok()? {
        Value::Object(map) => Some(map),
        Value::Null => Some(Map::new()),
        _ => None,
    }
}

fn parse_loose(yaml: &str) -> Map<String, Value> {
    let mut map = Map::new();
    let mut list_key: Option<String> = None;
    for line in yaml.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if let Some(item) = trimmed.strip_prefix("- ") {
            if let Some(key) = &list_key {
                if let Some(Value::Array(items)) = map.get_mut(key) {
                    items.push(loose_scalar(item));
                }
            }
            continue;
        }
        let Some((key, rest)) = trimmed.split_once(':') else {
            continue;
        };
        let key = key.trim();
        if key.is_empty() || key.contains(' ') || line.starts_with([' ', '\t']) {
            continue;
        }
        let rest = rest.trim();
        if rest.is_empty() {
            list_key = Some(key.to_string());
            map.insert(key.to_string(), Value::Array(Vec::new()));
        } else {
            list_key = None;
            let value = match rest.strip_prefix('[').and_then(|r| r.strip_suffix(']')) {
                Some(inner) => Value::Array(
                    inner
                        .split(',')
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(loose_scalar)
                        .collect(),
                ),
                None => loose_scalar(rest),
            };
            map.insert(key.to_string(), value);
        }
    }
    // A key with nothing after it and no list items is a null, not a list.
    for value in map.values_mut() {
        if matches!(value, Value::Array(items) if items.is_empty()) {
            *value = Value::Null;
        }
    }
    map
}

fn loose_scalar(raw: &str) -> Value {
    let raw = raw.trim();
    for quote in ['"', '\''] {
        if raw.len() >= 2 && raw.starts_with(quote) && raw.ends_with(quote) {
            return Value::String(raw[1..raw.len() - 1].to_string());
        }
    }
    match raw {
        "null" | "~" => Value::Null,
        "true" => Value::Bool(true),
        "false" => Value::Bool(false),
        _ => Value::String(raw.to_string()),
    }
}

/// Renders a document. Keys listed in `order` come first, in that order; the
/// rest follow alphabetically.
pub fn render(frontmatter: &Map<String, Value>, order: &[&str], body: &str) -> String {
    let mut out = String::from("---\n");
    let mut write = |key: &str, value: &Value| {
        out.push_str(key);
        out.push(':');
        let rendered = render_value(value);
        if !rendered.is_empty() {
            out.push(' ');
            out.push_str(&rendered);
        }
        out.push('\n');
    };
    for key in order {
        if let Some(value) = frontmatter.get(*key) {
            write(key, value);
        }
    }
    for (key, value) in frontmatter {
        if !order.contains(&key.as_str()) {
            write(key, value);
        }
    }
    out.push_str("---\n");
    if !body.is_empty() {
        out.push('\n');
        out.push_str(body);
        if !body.ends_with('\n') {
            out.push('\n');
        }
    }
    out
}

fn render_value(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(s) if is_plain_scalar(s) => s.clone(),
        // JSON is valid YAML flow syntax, including its string escapes.
        other => other.to_string(),
    }
}

fn is_plain_scalar(s: &str) -> bool {
    let Some(first) = s.chars().next() else {
        return false;
    };
    if !first.is_ascii_alphabetic() {
        return false;
    }
    if !s
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, ' ' | '_' | '-' | '.' | '/'))
        || s.ends_with(' ')
    {
        return false;
    }
    !matches!(
        s.to_ascii_lowercase().as_str(),
        "null" | "true" | "false" | "yes" | "no" | "on" | "off" | "y" | "n"
    )
}

/// Reads a scalar as text. Numbers and booleans are stringified, since YAML
/// turns unquoted `title: 1984` into a number.
pub fn get_string(map: &Map<String, Value>, key: &str) -> Option<String> {
    match map.get(key)? {
        Value::String(s) => {
            let s = s.trim();
            (!s.is_empty()).then(|| s.to_string())
        }
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

/// Reads a list of strings; also accepts a single comma-separated string.
pub fn get_list(map: &Map<String, Value>, key: &str) -> Vec<String> {
    let items: Vec<String> = match map.get(key) {
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(|item| match item {
                Value::String(s) => Some(s.clone()),
                Value::Number(n) => Some(n.to_string()),
                _ => None,
            })
            .collect(),
        Some(Value::String(s)) => s.split(',').map(str::to_string).collect(),
        Some(Value::Number(n)) => vec![n.to_string()],
        _ => Vec::new(),
    };
    items
        .into_iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

/// Byte offset at which the body starts: just after the closing line of the
/// frontmatter block, or after a byte-order mark when there is no block.
pub fn body_start(text: &str) -> usize {
    let bom = text.len() - text.strip_prefix('\u{feff}').unwrap_or(text).len();
    match split(&text[bom..]) {
        Some((_, body)) => text.len() - body.len(),
        None => bom,
    }
}

/// A string as a YAML scalar that reads back as that string.
fn yaml_scalar(text: &str) -> String {
    render_value(&Value::String(text.to_string()))
}

fn all_aliases(map: &Map<String, Value>) -> Vec<String> {
    let mut aliases = get_list(map, "aliases");
    aliases.extend(get_list(map, "alias"));
    aliases
}

/// The text of a note with `alias` appended to the `aliases` of its
/// frontmatter (a block is added when the note has none). The rest of the
/// file is left byte for byte as it is whenever the list can be extended in
/// place; otherwise the frontmatter is written afresh. `None` when the alias
/// could not be added without losing something.
pub fn add_alias(text: &str, alias: &str) -> Option<String> {
    let alias = alias.trim();
    let before = parse(text);
    let mut wanted = all_aliases(&before.frontmatter);
    if alias.is_empty() || wanted.iter().any(|known| known == alias) {
        return Some(text.to_string());
    }
    wanted.push(alias.to_string());
    let item = yaml_scalar(alias);
    let bom = text.len() - text.strip_prefix('\u{feff}').unwrap_or(text).len();
    let start = body_start(text);
    if start == bom {
        return Some(format!(
            "{}---\naliases: [{item}]\n---\n\n{}",
            &text[..bom],
            &text[bom..]
        ));
    }

    // In place: the lines of the block, between the two `---` lines.
    let block = &text[bom..start];
    let mut lines: Vec<String> = block.split_inclusive('\n').map(str::to_string).collect();
    let last = lines.len() - 1; // the closing `---`
    let key_line = (1..last).find(|&i| lines[i].starts_with("aliases:"));
    let key_line = key_line.or_else(|| (1..last).find(|&i| lines[i].starts_with("alias:")));
    match key_line {
        None => {
            // After the title when that is a one-line value, else at the end.
            let at = (1..last)
                .find(|&i| lines[i].starts_with("title:"))
                .filter(|&i| !lines[i + 1].starts_with([' ', '\t']))
                .map_or(last, |i| i + 1);
            lines.insert(at, format!("aliases: [{item}]\n"));
        }
        Some(i) => {
            let (key, rest) = lines[i].split_once(':')?;
            let (key, rest) = (key.to_string(), rest.trim().to_string());
            let is_item = |line: &str| {
                let line = line.trim_start();
                line == "-" || line.starts_with("- ")
            };
            if let Some(inner) = rest.strip_prefix('[').and_then(|r| r.strip_suffix(']')) {
                lines[i] = if inner.trim().is_empty() {
                    format!("{key}: [{item}]\n")
                } else {
                    format!("{key}: [{}, {item}]\n", inner.trim())
                };
            } else if rest.is_empty() {
                // A block list: add an item after the last one.
                let mut end = i;
                let mut j = i + 1;
                while j < last
                    && (is_item(lines[j].trim_end()) || lines[j].starts_with([' ', '\t']))
                {
                    if is_item(lines[j].trim_end()) {
                        end = j;
                    }
                    j += 1;
                }
                if end == i {
                    lines[i] = format!("{key}: [{item}]\n");
                } else {
                    let indent: String = lines[end]
                        .chars()
                        .take_while(|c| c.is_whitespace() && *c != '\n')
                        .collect();
                    lines.insert(end + 1, format!("{indent}- {item}\n"));
                }
            } else {
                lines[i] = format!("{key}: [{rest}, {item}]\n");
            }
        }
    }
    let edited = format!("{}{}{}", &text[..bom], lines.concat(), &text[start..]);
    let after = parse(&edited);
    let same_otherwise = |a: &Map<String, Value>, b: &Map<String, Value>| {
        let strip = |map: &Map<String, Value>| {
            let mut map = map.clone();
            map.remove("aliases");
            map.remove("alias");
            map
        };
        strip(a) == strip(b)
    };
    if all_aliases(&after.frontmatter) == wanted
        && same_otherwise(&before.frontmatter, &after.frontmatter)
        && after.body == before.body
    {
        return Some(edited);
    }

    // Afresh, which is only safe when the block was proper YAML.
    parse_yaml(&block[lines_first_len(block)..block.len() - closing_len(block)])?;
    let mut frontmatter = before.frontmatter.clone();
    frontmatter.remove("alias");
    frontmatter.insert(
        "aliases".into(),
        Value::Array(wanted.into_iter().map(Value::String).collect()),
    );
    let order = ["title", "aliases", "tags", "created", "updated", "sources"];
    Some(format!(
        "{}{}",
        &text[..bom],
        render(&frontmatter, &order, &before.body)
    ))
}

/// Length of the opening `---` line of a frontmatter block.
fn lines_first_len(block: &str) -> usize {
    block.split_inclusive('\n').next().map_or(0, str::len)
}

/// Length of the closing line of a frontmatter block.
fn closing_len(block: &str) -> usize {
    block.split_inclusive('\n').next_back().map_or(0, str::len)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_yaml_frontmatter_and_body() {
        let doc = parse("---\ntitle: Entropy\ntags: [physics, information]\naliases:\n  - Shannon entropy\n---\n\n# Entropy\n\nBody.\n");
        assert_eq!(get_string(&doc.frontmatter, "title").unwrap(), "Entropy");
        assert_eq!(
            get_list(&doc.frontmatter, "tags"),
            ["physics", "information"]
        );
        assert_eq!(get_list(&doc.frontmatter, "aliases"), ["Shannon entropy"]);
        assert_eq!(doc.body, "# Entropy\n\nBody.\n");
    }

    #[test]
    fn no_frontmatter_or_unterminated_is_all_body() {
        let doc = parse("# Just a note\n");
        assert!(doc.frontmatter.is_empty());
        assert_eq!(doc.body, "# Just a note\n");
        let doc = parse("---\ntitle: x\nno end");
        assert!(doc.frontmatter.is_empty());
        assert!(doc.body.starts_with("---"));
        // A horizontal rule later in the file is not frontmatter.
        let doc = parse("text\n---\nmore\n---\n");
        assert!(doc.frontmatter.is_empty());
    }

    #[test]
    fn handles_crlf_bom_and_empty_block() {
        let doc = parse("\u{feff}---\r\ntitle: A\r\n---\r\nBody\r\n");
        assert_eq!(get_string(&doc.frontmatter, "title").unwrap(), "A");
        assert_eq!(doc.body, "Body\r\n");
        let doc = parse("---\n---\nBody");
        assert!(doc.frontmatter.is_empty());
        assert_eq!(doc.body, "Body");
    }

    #[test]
    fn falls_back_on_invalid_yaml() {
        let doc = parse(
            "---\ntitle: Entropy: a measure of disorder\ntags: [a, b]\naliases:\n- \"H\"\n- S\nurl:\nstatus: failed\n---\nBody",
        );
        assert_eq!(
            get_string(&doc.frontmatter, "title").unwrap(),
            "Entropy: a measure of disorder"
        );
        assert_eq!(get_list(&doc.frontmatter, "tags"), ["a", "b"]);
        assert_eq!(get_list(&doc.frontmatter, "aliases"), ["H", "S"]);
        assert_eq!(doc.frontmatter["url"], Value::Null);
        assert_eq!(get_string(&doc.frontmatter, "status").unwrap(), "failed");
    }

    #[test]
    fn scalars_are_stringified_and_lists_are_lenient() {
        let doc = parse("---\ntitle: 1984\ntags: history, books\nflag: true\n---\n");
        assert_eq!(get_string(&doc.frontmatter, "title").unwrap(), "1984");
        assert_eq!(get_string(&doc.frontmatter, "flag").unwrap(), "true");
        assert_eq!(get_list(&doc.frontmatter, "tags"), ["history", "books"]);
        assert!(get_list(&doc.frontmatter, "missing").is_empty());
        assert!(get_string(&doc.frontmatter, "missing").is_none());
    }

    #[test]
    fn render_round_trips_awkward_values() {
        let mut map = Map::new();
        map.insert("id".into(), json!("20260101T000000-abc"));
        map.insert(
            "title".into(),
            json!("He said: \"hi\" # not a comment\nline two"),
        );
        map.insert("url".into(), Value::Null);
        map.insert("app".into(), json!("Safari"));
        map.insert("status".into(), json!("pending"));
        map.insert("weird".into(), json!("true"));
        map.insert("tags".into(), json!(["a b", "c"]));
        let text = render(&map, &["id", "status"], "Body text");
        assert!(
            text.starts_with("---\nid: \"20260101T000000-abc\"\nstatus: pending\napp: Safari\n")
        );
        assert!(text.contains("\nurl:\n"));
        assert!(text.ends_with("---\n\nBody text\n"));
        let doc = parse(&text);
        assert_eq!(doc.frontmatter, map);
        assert_eq!(doc.body, "Body text\n");
    }

    #[test]
    fn render_without_body() {
        let mut map = Map::new();
        map.insert("a".into(), json!("x"));
        assert_eq!(render(&map, &[], ""), "---\na: x\n---\n");
    }

    #[test]
    fn body_start_is_after_the_block() {
        assert_eq!(body_start("# No block\n"), 0);
        assert_eq!(body_start("---\ntitle: X\n---\n\n# X\n"), 17);
        assert_eq!(body_start("\u{feff}---\ntitle: X\n---\nBody"), 20);
        assert_eq!(body_start("---\nnever closed\n"), 0);
        assert_eq!(body_start("---\n---\n"), 8);
    }

    #[test]
    fn add_alias_extends_the_list_in_place() {
        let aliases = |text: &str| all_aliases(&parse(text).frontmatter);
        // Flow list.
        let text =
            "---\ntitle: \"Entropy: a primer\"\naliases: [H, 'S (x)']\ntags: [a]\n---\n\n# E\n";
        let out = add_alias(text, "old-name").unwrap();
        assert_eq!(
            out,
            "---\ntitle: \"Entropy: a primer\"\naliases: [H, 'S (x)', old-name]\ntags: [a]\n---\n\n# E\n"
        );
        // Already there: unchanged.
        assert_eq!(add_alias(&out, "old-name").unwrap(), out);
        // Block list, keeping its indentation; values that need quoting.
        let text = "---\naliases:\n    - One\n    - Two\ntitle: T\n---\nBody\n";
        assert_eq!(
            add_alias(text, "a: b").unwrap(),
            "---\naliases:\n    - One\n    - Two\n    - \"a: b\"\ntitle: T\n---\nBody\n"
        );
        // No key: after a one-line title, else at the end.
        assert_eq!(
            add_alias("---\ntitle: T\ntags: [x]\n---\nBody\n", "t").unwrap(),
            "---\ntitle: T\naliases: [t]\ntags: [x]\n---\nBody\n"
        );
        assert_eq!(
            add_alias("---\ntags: [x]\n---\nBody\n", "t").unwrap(),
            "---\ntags: [x]\naliases: [t]\n---\nBody\n"
        );
        // Empty key, scalar value, singular key.
        assert_eq!(
            add_alias("---\naliases:\ntitle: T\n---\n", "t").unwrap(),
            "---\naliases: [t]\ntitle: T\n---\n"
        );
        assert_eq!(
            aliases(&add_alias("---\naliases: One\n---\n", "t").unwrap()),
            ["One", "t"]
        );
        assert_eq!(
            aliases(&add_alias("---\nalias: One\n---\n", "t").unwrap()),
            ["One", "t"]
        );
        // No frontmatter at all.
        assert_eq!(
            add_alias("# Title\n\nBody\n", "old").unwrap(),
            "---\naliases: [old]\n---\n\n# Title\n\nBody\n"
        );
        // Invalid YAML (unquoted colon): the line-based reading still works.
        let loose = "---\ntitle: Entropy: a primer\ntags: [a]\n---\nBody\n";
        let out = add_alias(loose, "old").unwrap();
        assert_eq!(aliases(&out), ["old"]);
        assert_eq!(
            get_string(&parse(&out).frontmatter, "title").unwrap(),
            "Entropy: a primer"
        );
        // A shape that cannot be extended in place is written afresh, with
        // nothing lost.
        let odd = "---\ntitle: T\naliases: \"One, Two\"\nsources:\n  - title: S\n    url: https://e.org\n---\n\nBody\n";
        let out = add_alias(odd, "t").unwrap();
        let doc = parse(&out);
        assert_eq!(all_aliases(&doc.frontmatter), ["One", "Two", "t"]);
        assert_eq!(
            doc.frontmatter["sources"],
            parse(odd).frontmatter["sources"]
        );
        assert_eq!(doc.body, "Body\n");
    }
}
