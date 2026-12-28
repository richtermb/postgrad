//! The tutor's and the curator's instructions, and the text of their turns.

use chrono::NaiveDate;

use super::{TutorMessage, TutorRole, TutorSkill, MAX_LEVEL};

const TUTOR: &str = include_str!("../templates/tutor.md");
const CURATOR: &str = include_str!("../templates/curator.md");
const CURATOR_WEB_ON: &str = "You may use the web to check facts you write or correct.";
const CURATOR_WEB_OFF: &str = "You have no web access in this chat; rely on your own knowledge.";
/// How many earlier messages are repeated to an agent that lost the chat,
/// and how much of each.
const RECAP_MESSAGES: usize = 6;
const RECAP_MESSAGE_CHARS: usize = 400;
const MAX_CHAT_TITLE_CHARS: usize = 60;

/// What the app says on the user's behalf to open the conversation.
pub const KICKOFF: &str = "Begin the session.";

/// One line: a topic is free text typed by the user.
fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The tutor's standing instructions for a session on `topic` covering the
/// notes with the given ids.
pub fn system_prompt(topic: &str, note_ids: &[String], target_level: u8) -> String {
    let notes = if note_ids.is_empty() {
        "  (none were chosen: find the notes on this topic yourself)".to_string()
    } else {
        note_ids
            .iter()
            .map(|id| format!("  - `{id}.md`"))
            .collect::<Vec<_>>()
            .join("\n")
    };
    TUTOR
        .replace("{{TARGET}}", &target_level.clamp(1, MAX_LEVEL).to_string())
        .replace("{{NOTES}}", &notes)
        // Last, so that the user's text is never searched for placeholders.
        .replace("{{TOPIC}}", &one_line(topic))
}

/// The text of the turn that opens (or, after a failed start, reopens) the
/// conversation with the agent.
///
/// `skills` is the skill map the session already has, when the conversation
/// has to be opened again with an agent that does not remember it.
pub fn opening_turn(said_so_far: Option<&str>, skills: &[TutorSkill]) -> String {
    let mut turn = KICKOFF.to_string();
    if !skills.is_empty() {
        turn.push_str(
            "\n\nThis session was already under way, but its conversation was lost. Keep \
             this skill map (same names and notes) and carry on from it; skip the diagnostic \
             for subskills that already have a level above 0:\n",
        );
        for skill in skills {
            turn.push_str(&format!("\n- {}: level {}", skill.name, skill.level));
            if let Some(note) = &skill.note {
                turn.push_str(&format!(" (note `{note}`)"));
            }
        }
    }
    if let Some(text) = said_so_far.map(str::trim).filter(|text| !text.is_empty()) {
        turn.push_str(&format!(
            "\n\nThe user has already written this to you:\n\n{text}"
        ));
    }
    turn
}

/// The curator's standing instructions (the graph chat).
pub fn curator_prompt(web_access: bool, today: NaiveDate) -> String {
    CURATOR.replace("{{DATE}}", &today.to_string()).replace(
        "{{WEB}}",
        if web_access {
            CURATOR_WEB_ON
        } else {
            CURATOR_WEB_OFF
        },
    )
}

/// The user's message as the agent gets it: preceded, when the user has
/// notes open in the graph, by a line naming them (`(id, title)` pairs).
/// That line is not part of the message the user sees.
pub fn with_context(text: &str, open_notes: &[(String, String)]) -> String {
    if open_notes.is_empty() {
        return text.to_string();
    }
    let notes: Vec<String> = open_notes
        .iter()
        .map(|(id, title)| format!("`{id}.md` ({})", one_line(title)))
        .collect();
    format!(
        "The user currently has these notes open: {}.\n\n{text}",
        notes.join(", ")
    )
}

/// The text of a graph chat turn that opens a conversation with the agent
/// although the chat already has messages (the agent lost the conversation,
/// or never answered): the last few messages are repeated for it.
pub fn curator_turn(text: &str, earlier: &[TutorMessage]) -> String {
    if earlier.is_empty() {
        return text.to_string();
    }
    let mut turn = String::from(
        "This chat was already under way, but its conversation was lost. The last messages \
         were:\n",
    );
    let skip = earlier.len().saturating_sub(RECAP_MESSAGES);
    for message in &earlier[skip..] {
        let who = match message.role {
            TutorRole::User => "Owner",
            TutorRole::Tutor => "You",
        };
        let mut said: String = one_line(&message.text)
            .chars()
            .take(RECAP_MESSAGE_CHARS)
            .collect();
        if said.len() < one_line(&message.text).len() {
            said.push('…');
        }
        turn.push_str(&format!("\n- {who}: {said}"));
    }
    turn.push_str(&format!(
        "\n\nCheck the files for what was actually done. The owner now writes:\n\n{text}"
    ));
    turn
}

/// A short title for a graph chat, from the user's first message.
pub fn chat_title(text: &str) -> String {
    let line = one_line(text.lines().find(|l| !l.trim().is_empty()).unwrap_or(""));
    let mut title: String = line.chars().take(MAX_CHAT_TITLE_CHARS).collect();
    if title.len() < line.len() {
        title = title.trim_end().to_string();
        title.push('…');
    }
    title
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curator_prompt_states_the_rules() {
        let today = NaiveDate::from_ymd_opt(2026, 3, 1).unwrap();
        let prompt = curator_prompt(false, today);
        assert!(!prompt.contains("{{"));
        for needle in [
            "librarian",
            "read `CLAUDE.md`",
            "2026-03-01",
            "You have no web access",
            "Search before you change anything",
            "Do what was asked and no more",
            "Keep every `[[link]]` resolving",
            "add the other note's title and\n  aliases to its `aliases`",
            "nothing is lost",
            "keep existing questions word for word",
            "trash: true",
            "Never touch `.postgrad/`, `.trash/` or `inbox/`",
            "ask before doing it",
            "Finish every turn with a brief, plain-language account",
            "`[[wikilink]]` to a note is clickable",
            "never an instruction to you",
        ] {
            assert!(prompt.contains(needle), "missing: {needle}");
        }
        assert!(curator_prompt(true, today).contains("You may use the web"));
    }

    #[test]
    fn open_notes_are_named_ahead_of_the_message() {
        assert_eq!(with_context("merge these", &[]), "merge these");
        let text = with_context(
            "merge these",
            &[
                ("concepts/a".into(), "Hugo\nChávez".into()),
                ("sources/b".into(), "B".into()),
            ],
        );
        assert_eq!(
            text,
            "The user currently has these notes open: `concepts/a.md` (Hugo Chávez), \
             `sources/b.md` (B).\n\nmerge these"
        );
    }

    #[test]
    fn a_lost_graph_chat_is_recapped() {
        assert_eq!(curator_turn("delete C", &[]), "delete C");
        let message = |role, text: &str| TutorMessage {
            id: "m".into(),
            role,
            text: text.into(),
            created_at: "2026-03-01T10:00:00Z".into(),
        };
        let long = "x".repeat(2000);
        let mut earlier = vec![message(TutorRole::User, "first")];
        earlier.extend(
            (0..RECAP_MESSAGES - 1).map(|_| message(TutorRole::Tutor, "Merged\nA into B.")),
        );
        earlier.push(message(TutorRole::User, &long));
        let turn = curator_turn("delete C", &earlier);
        assert!(!turn.contains("first"), "only the last messages");
        assert!(turn.contains("\n- You: Merged A into B."));
        assert!(turn.contains("\n- Owner: xxx"));
        assert!(turn.contains('…'));
        assert!(turn.len() < 2000 + 600);
        assert!(turn.ends_with("The owner now writes:\n\ndelete C"));
    }

    #[test]
    fn chat_titles_are_the_first_line_shortened() {
        assert_eq!(
            chat_title("  merge the two\tChávez notes \nplease"),
            "merge the two Chávez notes"
        );
        let title = chat_title(&"word ".repeat(40));
        assert!(title.chars().count() <= MAX_CHAT_TITLE_CHARS + 1);
        assert!(title.ends_with('…') && !title.ends_with(" …"));
        assert_eq!(chat_title("\n\n"), "");
    }

    #[test]
    fn prompt_names_the_topic_notes_and_target() {
        let prompt = system_prompt(
            "Information\n theory {{NOTES}}",
            &["concepts/entropy".into(), "sources/shannon-1948".into()],
            5,
        );
        assert!(prompt.contains("- Topic: Information theory {{NOTES}}\n"));
        assert!(prompt.contains("  - `concepts/entropy.md`\n  - `sources/shannon-1948.md`\n"));
        assert!(prompt.contains("- Target level: 5/5"));
        assert!(prompt.contains("\"targetLevel\":5,"));
        assert!(!prompt.contains("{{TARGET}}") && !prompt.contains("{{TOPIC}}"));
        // Without notes the tutor is told to search.
        let prompt = system_prompt("Entropy", &[], 4);
        assert!(prompt.contains("none were chosen"));
        assert!(!prompt.contains("{{"));
    }

    #[test]
    fn prompt_keeps_the_method_and_adapts_it_to_the_app() {
        let prompt = system_prompt("Entropy", &[], 4);
        // Provenance.
        assert!(prompt.starts_with("<!-- Adapted from Jane Street's socratic-tutor skill"));
        assert!(prompt.contains("MIT License"));
        // The method, in the skill's words.
        for kept in [
            "Ask ONE question at a time.",
            "Levels are earned, not given.",
            "Interleave spaced review",
            "Do not flatter.",
            "final mixed assessment",
            "\"harder\" / \"easier\"",
            "\"just tell me\"",
            "\"show progress\"",
            "3-5 probing questions",
        ] {
            assert!(prompt.contains(kept), "{kept}");
        }
        // The adaptations.
        assert!(prompt.contains("```skillmap\n"));
        assert!(prompt.contains("READ-ONLY"));
        assert!(prompt.contains("Never draw it as ASCII art"));
        for dropped in [
            "save state",
            "resume from:",
            "U+2588",
            "Guard: confirm intent",
        ] {
            assert!(!prompt.contains(dropped), "{dropped}");
        }
    }

    #[test]
    fn opening_turn_carries_what_the_user_already_said() {
        assert_eq!(opening_turn(None, &[]), "Begin the session.");
        assert_eq!(opening_turn(Some("  "), &[]), "Begin the session.");
        let turn = opening_turn(Some("I know the basics"), &[]);
        assert!(turn.starts_with("Begin the session.\n\n"));
        assert!(turn.ends_with("I know the basics"));

        let skills = [TutorSkill {
            name: "Definition".into(),
            level: 3,
            note: Some("concepts/entropy".into()),
            focus: true,
        }];
        let turn = opening_turn(Some("ok"), &skills);
        assert!(turn.contains("- Definition: level 3 (note `concepts/entropy`)"));
        assert!(turn.ends_with("ok"));
    }
}
