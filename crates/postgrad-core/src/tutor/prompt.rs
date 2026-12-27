//! The tutor's instructions and the opening turn.

use super::{TutorSkill, MAX_LEVEL};

const TUTOR: &str = include_str!("../templates/tutor.md");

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

#[cfg(test)]
mod tests {
    use super::*;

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
