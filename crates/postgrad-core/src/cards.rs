//! Flashcard parsing.
//!
//! Cards live in a `## Flashcards` section of a note:
//!
//! ```text
//! ## Flashcards
//!
//! Q: question (may span lines until the answer starts)
//! A: answer (may span lines until a blank line or the next question)
//! ```

use std::sync::OnceLock;

use regex::Regex;
use sha2::{Digest, Sha256};

use crate::vault::hex;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedCard {
    /// Stable id: hash of the note id and the normalized question.
    pub id: String,
    /// Hash of the normalized question alone; lets a card keep its history
    /// when its note is renamed or merged into another.
    pub question_hash: String,
    pub question: String,
    pub answer: String,
}

fn heading_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^(#{1,6})\s+(.*?)\s*#*\s*$").unwrap())
}

/// `Q:` / `A:` markers, tolerating the decorations LLMs like to add:
/// `**Q:**`, `- Q:`, `Q1:`, `Question:`.
fn marker_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"^\s*(?:[-*+]\s+|\d+[.)]\s+)?(?:\*\*|__)?(?i:(q|a|question|answer))\s*\d*\s*(?:\*\*|__)?\s*[:.]\s*(?:\*\*|__)?\s*(.*)$")
            .unwrap()
    })
}

fn is_flashcards_title(title: &str) -> bool {
    let normalized: String = title
        .chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect();
    matches!(normalized.as_str(), "flashcards" | "flashcard" | "cards")
}

/// Collapses whitespace and lowercases; the basis of card identity.
pub fn normalize_question(question: &str) -> String {
    question
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

pub fn card_id(note_id: &str, question: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(note_id.as_bytes());
    hasher.update([0]);
    hasher.update(normalize_question(question).as_bytes());
    hex(&hasher.finalize()[..8])
}

fn question_hash(question: &str) -> String {
    hex(&Sha256::digest(normalize_question(question).as_bytes())[..8])
}

/// Extracts the cards of a note from its Markdown body.
pub fn parse_cards(note_id: &str, body: &str) -> Vec<ParsedCard> {
    #[derive(PartialEq)]
    enum Part {
        None,
        Question,
        Answer,
    }

    let mut cards: Vec<ParsedCard> = Vec::new();
    let mut section_level: Option<usize> = None;
    let mut in_fence = false;
    let mut part = Part::None;
    let mut question = String::new();
    let mut answer = String::new();

    let mut flush = |question: &mut String, answer: &mut String| {
        let q = question.trim().to_string();
        let a = answer.trim().to_string();
        question.clear();
        answer.clear();
        if q.is_empty() || a.is_empty() {
            return;
        }
        let id = card_id(note_id, &q);
        if cards.iter().all(|card| card.id != id) {
            cards.push(ParsedCard {
                id,
                question_hash: question_hash(&q),
                question: q,
                answer: a,
            });
        }
    };

    for line in body.lines() {
        let fence = line.trim_start().starts_with("```") || line.trim_start().starts_with("~~~");
        if fence {
            in_fence = !in_fence;
        }
        if !in_fence && !fence {
            if let Some(caps) = heading_re().captures(line) {
                let level = caps[1].len();
                match section_level {
                    Some(current) if level <= current => {
                        flush(&mut question, &mut answer);
                        part = Part::None;
                        section_level = is_flashcards_title(&caps[2]).then_some(level);
                        continue;
                    }
                    None if is_flashcards_title(&caps[2]) => {
                        section_level = Some(level);
                        continue;
                    }
                    _ => {}
                }
            }
        }
        if section_level.is_none() {
            continue;
        }
        if !in_fence && !fence {
            if line.trim().is_empty() {
                if part == Part::Answer {
                    flush(&mut question, &mut answer);
                    part = Part::None;
                }
                continue;
            }
            if let Some(caps) = marker_re().captures(line) {
                let is_question = caps[1].to_ascii_lowercase().starts_with('q');
                let rest = caps[2].trim();
                if is_question {
                    flush(&mut question, &mut answer);
                    question.push_str(rest);
                    part = Part::Question;
                    continue;
                } else if part == Part::Question {
                    answer.push_str(rest);
                    part = Part::Answer;
                    continue;
                }
            }
        }
        let target = match part {
            Part::Question => &mut question,
            Part::Answer => &mut answer,
            Part::None => continue,
        };
        if !target.is_empty() {
            target.push('\n');
        }
        target.push_str(line.trim_end());
    }
    flush(&mut question, &mut answer);
    cards
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_basic_and_multiline_cards() {
        let body = "# Entropy\n\nText with Q: not a card.\n\n## Flashcards\n\nQ: What does entropy measure?\nA: Uncertainty.\n\nQ: A question that\nspans two lines?\nA: An answer that\nalso spans lines.\n\nQ: Third?\nA: Yes.\n";
        let cards = parse_cards("concepts/entropy", body);
        assert_eq!(cards.len(), 3);
        assert_eq!(cards[0].question, "What does entropy measure?");
        assert_eq!(cards[0].answer, "Uncertainty.");
        assert_eq!(cards[1].question, "A question that\nspans two lines?");
        assert_eq!(cards[1].answer, "An answer that\nalso spans lines.");
        assert_eq!(cards[2].answer, "Yes.");
    }

    #[test]
    fn no_section_no_cards() {
        assert!(parse_cards("n", "Q: floating question\nA: floating answer\n").is_empty());
        assert!(parse_cards("n", "").is_empty());
    }

    #[test]
    fn section_ends_at_next_heading_of_same_or_higher_level() {
        let body = "## Flashcards\nQ: one?\nA: 1\n\n### Sub heading inside\nQ: two?\nA: 2\n\n## References\nQ: not a card?\nA: no\n\n# Flashcards\nQ: three?\nA: 3\n";
        let cards = parse_cards("n", body);
        let questions: Vec<&str> = cards.iter().map(|c| c.question.as_str()).collect();
        assert_eq!(questions, ["one?", "two?", "three?"]);
    }

    #[test]
    fn tolerates_llm_decorations() {
        let body = "## Flash cards ##\n\n**Q:** Bold question?\n**A:** Bold answer.\n\n- Q: Bullet question?\n- A: Bullet answer.\n\n1. Q: Numbered?\n   A: Indented answer.\n\nQ1: Numbered marker?\nA1: Works.\n\nQuestion: Long form?\nAnswer: Also works.\n\n**Q**: Bold outside colon?\n**A**: Fine.\n";
        let cards = parse_cards("n", body);
        let pairs: Vec<(&str, &str)> = cards
            .iter()
            .map(|c| (c.question.as_str(), c.answer.as_str()))
            .collect();
        assert_eq!(
            pairs,
            [
                ("Bold question?", "Bold answer."),
                ("Bullet question?", "Bullet answer."),
                ("Numbered?", "Indented answer."),
                ("Numbered marker?", "Works."),
                ("Long form?", "Also works."),
                ("Bold outside colon?", "Fine."),
            ]
        );
    }

    #[test]
    fn incomplete_cards_are_dropped_and_blank_line_ends_answer() {
        let body = "## Flashcards\nQ: no answer?\n\nQ: has answer?\nA: yes it does\n\nstray paragraph, not part of the answer\n\nA: orphan answer\nQ: trailing question without answer";
        let cards = parse_cards("n", body);
        assert_eq!(cards.len(), 1);
        assert_eq!(cards[0].question, "has answer?");
        assert_eq!(cards[0].answer, "yes it does");
    }

    #[test]
    fn answer_text_starting_with_a_letter_marker_is_not_split() {
        // "A." inside an answer continuation must not start a new answer.
        let body =
            "## Flashcards\nQ: Which option?\nA: Option one\nA. is the label used in the paper\n";
        let cards = parse_cards("n", body);
        assert_eq!(cards.len(), 1);
        assert_eq!(
            cards[0].answer,
            "Option one\nA. is the label used in the paper"
        );
    }

    #[test]
    fn code_fences_are_kept_in_answers_and_hide_headings() {
        let body = "```md\n## Flashcards\nQ: in a code sample?\nA: ignored\n```\n\n## Flashcards\nQ: How do you print in Python?\nA: Use print:\n```python\n# not a heading\nprint('Q: hi')\n```\n\nQ: next?\nA: ok\n";
        let cards = parse_cards("n", body);
        assert_eq!(cards.len(), 2);
        assert!(cards[0]
            .answer
            .contains("# not a heading\nprint('Q: hi')\n```"));
        assert_eq!(cards[1].question, "next?");
    }

    #[test]
    fn ids_are_stable_and_scoped_to_note_and_question() {
        let a = parse_cards("concepts/a", "## Flashcards\nQ: What   is X?\nA: one\n");
        let edited = parse_cards(
            "concepts/a",
            "New intro paragraph.\n\n## Flashcards\nQ: Brand new?\nA: yes\n\nQ: what is x?\nA: a better answer\n",
        );
        assert_eq!(a[0].id, edited[1].id, "unrelated edits keep the id");
        assert_ne!(a[0].id, edited[0].id);
        let other_note = parse_cards("concepts/b", "## Flashcards\nQ: What is X?\nA: one\n");
        assert_ne!(a[0].id, other_note[0].id);
        assert_eq!(a[0].question_hash, other_note[0].question_hash);
        assert_eq!(a[0].id.len(), 16);
        let reworded = parse_cards("concepts/a", "## Flashcards\nQ: What is Y?\nA: one\n");
        assert_ne!(a[0].id, reworded[0].id);
    }

    #[test]
    fn duplicate_questions_in_one_note_collapse() {
        let cards = parse_cards("n", "## Flashcards\nQ: same?\nA: 1\n\nQ: Same?\nA: 2\n");
        assert_eq!(cards.len(), 1);
        assert_eq!(cards[0].answer, "1");
    }
}
