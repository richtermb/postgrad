//! Spaced-repetition schedule, persisted in `.postgrad/reviews.sqlite`.
//!
//! Scheduling is FSRS (via the `rs-fsrs` crate) with its default parameters.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use chrono::{DateTime, Duration, FixedOffset, Local, NaiveDate, Offset, SecondsFormat, Utc};
use rs_fsrs::{Card as FsrsCard, Rating as FsrsRating, State as FsrsState, FSRS};
use rusqlite::{params, Connection, OptionalExtension, Row};
use serde::{Deserialize, Serialize};

use crate::cards::card_id;
use crate::error::{Error, Result};
use crate::notes::ParsedNote;

pub const DEFAULT_NEW_CARDS_PER_DAY: u32 = 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CardState {
    New,
    Learning,
    Review,
    Relearning,
}

impl CardState {
    fn from_i64(value: i64) -> Self {
        match value {
            1 => Self::Learning,
            2 => Self::Review,
            3 => Self::Relearning,
            _ => Self::New,
        }
    }

    fn to_fsrs(self) -> FsrsState {
        match self {
            Self::New => FsrsState::New,
            Self::Learning => FsrsState::Learning,
            Self::Review => FsrsState::Review,
            Self::Relearning => FsrsState::Relearning,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Card {
    pub id: String,
    pub note_id: String,
    pub note_title: String,
    pub question: String,
    pub answer: String,
    /// RFC 3339, UTC. New cards are due from the moment they are first seen.
    pub due: Option<String>,
    pub state: CardState,
    pub reps: u32,
    pub lapses: u32,
    /// Current interval in days (fractional while the card is in learning).
    pub interval_days: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewStats {
    /// Previously seen cards that are due.
    pub due_now: u32,
    /// New cards that may still be introduced today.
    pub new_available: u32,
    pub reviewed_today: u32,
    /// Cards currently present in notes.
    pub total_cards: u32,
    /// Consecutive days with at least one review, ending today or yesterday.
    pub streak_days: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SyncReport {
    pub added: usize,
    pub updated: usize,
    pub removed: usize,
    pub restored: usize,
    /// Cards that followed their question to another note.
    pub moved: usize,
}

impl SyncReport {
    pub fn changed(&self) -> bool {
        *self != Self::default()
    }
}

/// The current instant plus the local UTC offset, which decides where "today"
/// starts for daily limits, counts and streaks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Clock {
    pub now: DateTime<Utc>,
    pub offset: FixedOffset,
}

impl Clock {
    pub fn system() -> Self {
        let local = Local::now();
        Self {
            now: local.with_timezone(&Utc),
            offset: local.offset().fix(),
        }
    }

    pub fn utc(now: DateTime<Utc>) -> Self {
        Self {
            now,
            offset: Utc.fix(),
        }
    }

    fn today(&self) -> NaiveDate {
        self.now.with_timezone(&self.offset).date_naive()
    }
}

pub fn parse_rating(rating: u8) -> Result<FsrsRating> {
    match rating {
        1 => Ok(FsrsRating::Again),
        2 => Ok(FsrsRating::Hard),
        3 => Ok(FsrsRating::Good),
        4 => Ok(FsrsRating::Easy),
        other => Err(Error::Invalid(format!(
            "rating must be 1 (again), 2 (hard), 3 (good) or 4 (easy), got {other}"
        ))),
    }
}

fn ts(time: DateTime<Utc>) -> String {
    // Fixed-width UTC, so that string comparison in SQL is chronological.
    time.to_rfc3339_opts(SecondsFormat::Millis, true)
}

fn parse_ts(text: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(text)
        .ok()
        .map(|t| t.with_timezone(&Utc))
}

const CARD_COLUMNS: &str = "id, note_id, note_title, question, answer, state, due, stability, \
     difficulty, elapsed_days, scheduled_days, reps, lapses, last_review";

struct CardRow {
    card: Card,
    stability: f64,
    difficulty: f64,
    elapsed_days: i64,
    scheduled_days: i64,
    last_review: Option<String>,
}

fn read_row(row: &Row<'_>) -> rusqlite::Result<CardRow> {
    let due: Option<String> = row.get(6)?;
    let last_review: Option<String> = row.get(13)?;
    let state = CardState::from_i64(row.get(5)?);
    let interval_days = match (
        state,
        due.as_deref().and_then(parse_ts),
        last_review.as_deref().and_then(parse_ts),
    ) {
        (CardState::New, _, _) => 0.0,
        (_, Some(due), Some(last)) => {
            let days = (due - last).num_seconds().max(0) as f64 / 86_400.0;
            (days * 1000.0).round() / 1000.0
        }
        _ => 0.0,
    };
    Ok(CardRow {
        card: Card {
            id: row.get(0)?,
            note_id: row.get(1)?,
            note_title: row.get(2)?,
            question: row.get(3)?,
            answer: row.get(4)?,
            due,
            state,
            reps: row.get(11)?,
            lapses: row.get(12)?,
            interval_days,
        },
        stability: row.get(7)?,
        difficulty: row.get(8)?,
        elapsed_days: row.get(9)?,
        scheduled_days: row.get(10)?,
        last_review,
    })
}

pub struct SrsStore {
    conn: Connection,
    fsrs: FSRS,
}

impl SrsStore {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        Self::with_connection(Connection::open(path)?)
    }

    pub fn in_memory() -> Result<Self> {
        Self::with_connection(Connection::open_in_memory()?)
    }

    fn with_connection(conn: Connection) -> Result<Self> {
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS cards (
                id TEXT PRIMARY KEY,
                note_id TEXT NOT NULL,
                note_title TEXT NOT NULL DEFAULT '',
                question TEXT NOT NULL,
                answer TEXT NOT NULL,
                question_hash TEXT NOT NULL DEFAULT '',
                position INTEGER NOT NULL DEFAULT 0,
                active INTEGER NOT NULL DEFAULT 1,
                state INTEGER NOT NULL DEFAULT 0,
                due TEXT,
                stability REAL NOT NULL DEFAULT 0,
                difficulty REAL NOT NULL DEFAULT 0,
                elapsed_days INTEGER NOT NULL DEFAULT 0,
                scheduled_days INTEGER NOT NULL DEFAULT 0,
                reps INTEGER NOT NULL DEFAULT 0,
                lapses INTEGER NOT NULL DEFAULT 0,
                last_review TEXT,
                created_at TEXT NOT NULL
            );
            CREATE INDEX IF NOT EXISTS cards_due ON cards (active, state, due);
            CREATE INDEX IF NOT EXISTS cards_note ON cards (note_id);
            CREATE TABLE IF NOT EXISTS reviews (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                card_id TEXT NOT NULL,
                rating INTEGER NOT NULL,
                reviewed_at TEXT NOT NULL,
                day TEXT NOT NULL,
                state_before INTEGER NOT NULL,
                state_after INTEGER NOT NULL,
                elapsed_days INTEGER NOT NULL,
                scheduled_days INTEGER NOT NULL,
                due_after TEXT NOT NULL
            );
            CREATE INDEX IF NOT EXISTS reviews_day ON reviews (day);
            CREATE INDEX IF NOT EXISTS reviews_card ON reviews (card_id);",
        )?;
        Ok(Self {
            conn,
            fsrs: FSRS::default(),
        })
    }

    /// Reconciles the cards parsed from notes with the database.
    ///
    /// New cards are inserted as `new`, due now. Cards no longer present in
    /// any note are deactivated (their history is kept, and they come back
    /// with it if the card reappears). A card whose question moved to another
    /// note keeps its schedule.
    pub fn sync(&mut self, notes: &[ParsedNote], now: DateTime<Utc>) -> Result<SyncReport> {
        let mut report = SyncReport::default();
        let tx = self.conn.transaction()?;
        {
            struct Existing {
                note_id: String,
                note_title: String,
                question: String,
                answer: String,
                position: i64,
                active: bool,
            }
            let mut existing: HashMap<String, Existing> = HashMap::new();
            let mut by_question: HashMap<String, Vec<String>> = HashMap::new();
            {
                let mut stmt = tx.prepare(
                    "SELECT id, note_id, note_title, question, answer, position, active, question_hash FROM cards",
                )?;
                let mut rows = stmt.query([])?;
                while let Some(row) = rows.next()? {
                    let id: String = row.get(0)?;
                    by_question.entry(row.get(7)?).or_default().push(id.clone());
                    existing.insert(
                        id,
                        Existing {
                            note_id: row.get(1)?,
                            note_title: row.get(2)?,
                            question: row.get(3)?,
                            answer: row.get(4)?,
                            position: row.get(5)?,
                            active: row.get(6)?,
                        },
                    );
                }
            }

            let parsed_ids: HashSet<&str> = notes
                .iter()
                .flat_map(|note| note.cards.iter().map(|card| card.id.as_str()))
                .collect();
            let mut seen: HashSet<String> = HashSet::new();
            let mut position = 0i64;
            for note in notes {
                for card in &note.cards {
                    position += 1;
                    if !seen.insert(card.id.clone()) {
                        continue;
                    }
                    if let Some(old) = existing.get(&card.id) {
                        let dirty = old.note_title != note.title
                            || old.question != card.question
                            || old.answer != card.answer
                            || old.position != position
                            || old.note_id != note.id
                            || !old.active;
                        if dirty {
                            tx.execute(
                                "UPDATE cards SET note_id = ?2, note_title = ?3, question = ?4, answer = ?5, \
                                 position = ?6, question_hash = ?7, active = 1 WHERE id = ?1",
                                params![card.id, note.id, note.title, card.question, card.answer, position, card.question_hash],
                            )?;
                            if !old.active {
                                report.restored += 1;
                            } else if old.question != card.question || old.answer != card.answer {
                                report.updated += 1;
                            }
                        }
                        continue;
                    }
                    // Not known under this id. If exactly one stored card has
                    // the same question and is itself gone from the notes, the
                    // card moved (note renamed or merged): carry its schedule.
                    let orphans: Vec<&String> = by_question
                        .get(&card.question_hash)
                        .map(|ids| {
                            ids.iter()
                                .filter(|id| {
                                    !parsed_ids.contains(id.as_str()) && !seen.contains(*id)
                                })
                                .collect()
                        })
                        .unwrap_or_default();
                    if let [old_id] = orphans[..] {
                        tx.execute(
                            "UPDATE cards SET id = ?2, note_id = ?3, note_title = ?4, question = ?5, answer = ?6, \
                             position = ?7, active = 1 WHERE id = ?1",
                            params![old_id, card.id, note.id, note.title, card.question, card.answer, position],
                        )?;
                        tx.execute(
                            "UPDATE reviews SET card_id = ?2 WHERE card_id = ?1",
                            params![old_id, card.id],
                        )?;
                        seen.insert(old_id.clone());
                        report.moved += 1;
                        continue;
                    }
                    tx.execute(
                        "INSERT INTO cards (id, note_id, note_title, question, answer, question_hash, position, \
                         active, state, due, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 1, 0, ?8, ?8)",
                        params![card.id, note.id, note.title, card.question, card.answer, card.question_hash, position, ts(now)],
                    )?;
                    report.added += 1;
                }
            }
            for (id, old) in &existing {
                if old.active && !seen.contains(id) {
                    tx.execute("UPDATE cards SET active = 0 WHERE id = ?1", params![id])?;
                    report.removed += 1;
                }
            }
        }
        tx.commit()?;
        Ok(report)
    }

    /// Follows a note to its new id: its cards (whose ids are derived from
    /// the note's id) keep their schedule and their review log. Returns how
    /// many cards moved.
    pub fn rename_note(&mut self, old_id: &str, new_id: &str) -> Result<usize> {
        if old_id == new_id {
            return Ok(0);
        }
        let tx = self.conn.transaction()?;
        let cards: Vec<(String, String)> = {
            let mut stmt = tx.prepare("SELECT id, question FROM cards WHERE note_id = ?1")?;
            let rows = stmt.query_map(params![old_id], |row| Ok((row.get(0)?, row.get(1)?)))?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        let mut moved = 0;
        for (id, question) in cards {
            let new_card_id = card_id(new_id, &question);
            let taken: bool = tx.query_row(
                "SELECT EXISTS (SELECT 1 FROM cards WHERE id = ?1)",
                params![new_card_id],
                |row| row.get(0),
            )?;
            if taken {
                // Already known under the new id; the next sync settles
                // which of the two is in the notes.
                continue;
            }
            tx.execute(
                "UPDATE cards SET id = ?2, note_id = ?3 WHERE id = ?1",
                params![id, new_card_id, new_id],
            )?;
            tx.execute(
                "UPDATE reviews SET card_id = ?2 WHERE card_id = ?1",
                params![id, new_card_id],
            )?;
            moved += 1;
        }
        tx.commit()?;
        Ok(moved)
    }

    fn row(&self, card_id: &str) -> Result<CardRow> {
        self.conn
            .query_row(
                &format!("SELECT {CARD_COLUMNS} FROM cards WHERE id = ?1"),
                params![card_id],
                read_row,
            )
            .optional()?
            .ok_or_else(|| Error::NotFound(format!("card {card_id}")))
    }

    pub fn get_card(&self, card_id: &str) -> Result<Card> {
        Ok(self.row(card_id)?.card)
    }

    fn query_cards(&self, sql: &str, params: impl rusqlite::Params) -> Result<Vec<Card>> {
        let mut stmt = self.conn.prepare(sql)?;
        let cards = stmt
            .query_map(params, read_row)?
            .map(|row| row.map(|r| r.card))
            .collect::<rusqlite::Result<Vec<Card>>>()?;
        Ok(cards)
    }

    /// The active cards of one note, in note order.
    pub fn cards_for_note(&self, note_id: &str) -> Result<Vec<Card>> {
        self.query_cards(
            &format!("SELECT {CARD_COLUMNS} FROM cards WHERE active = 1 AND note_id = ?1 ORDER BY position"),
            params![note_id],
        )
    }

    /// Per note: `(active cards, cards due now including new ones)`.
    pub fn card_counts(&self, now: DateTime<Utc>) -> Result<HashMap<String, (u32, u32)>> {
        let mut stmt = self.conn.prepare(
            "SELECT note_id, COUNT(*), SUM(CASE WHEN due IS NULL OR due <= ?1 THEN 1 ELSE 0 END) \
             FROM cards WHERE active = 1 GROUP BY note_id",
        )?;
        let mut counts = HashMap::new();
        let mut rows = stmt.query(params![ts(now)])?;
        while let Some(row) = rows.next()? {
            counts.insert(row.get(0)?, (row.get(1)?, row.get(2)?));
        }
        Ok(counts)
    }

    fn count(&self, sql: &str, params: impl rusqlite::Params) -> Result<u32> {
        Ok(self.conn.query_row(sql, params, |row| row.get(0))?)
    }

    /// How many more new cards may be introduced today.
    fn new_budget(&self, clock: Clock, new_per_day: u32) -> Result<u32> {
        let introduced = self.count(
            "SELECT COUNT(DISTINCT card_id) FROM reviews WHERE day = ?1 AND state_before = 0",
            params![clock.today().to_string()],
        )?;
        Ok(new_per_day.saturating_sub(introduced))
    }

    /// The review queue: due cards first (most overdue first), then new cards
    /// up to what is left of today's `new_per_day` allowance.
    pub fn list_due(&self, clock: Clock, limit: usize, new_per_day: u32) -> Result<Vec<Card>> {
        let limit = limit.min(10_000);
        let mut cards = self.query_cards(
            &format!(
                "SELECT {CARD_COLUMNS} FROM cards WHERE active = 1 AND state != 0 AND due <= ?1 \
                 ORDER BY due, position LIMIT ?2"
            ),
            params![ts(clock.now), limit as i64],
        )?;
        let room = (limit - cards.len()).min(self.new_budget(clock, new_per_day)? as usize);
        if room > 0 {
            cards.extend(self.query_cards(
                &format!(
                    "SELECT {CARD_COLUMNS} FROM cards WHERE active = 1 AND state = 0 \
                     ORDER BY created_at, position LIMIT ?1"
                ),
                params![room as i64],
            )?);
        }
        Ok(cards)
    }

    /// Applies a rating (1 again, 2 hard, 3 good, 4 easy), reschedules the
    /// card and appends to the review log.
    pub fn grade(&mut self, card_id: &str, rating: u8, clock: Clock) -> Result<Card> {
        let rating = parse_rating(rating)?;
        let row = self.row(card_id)?;
        let now = clock.now;
        let last_review = row.last_review.as_deref().and_then(parse_ts).unwrap_or(now);
        let before = FsrsCard {
            due: row.card.due.as_deref().and_then(parse_ts).unwrap_or(now),
            stability: row.stability,
            difficulty: row.difficulty,
            elapsed_days: row.elapsed_days,
            scheduled_days: row.scheduled_days,
            reps: row.card.reps as i32,
            lapses: row.card.lapses as i32,
            state: row.card.state.to_fsrs(),
            // A review recorded "before" the previous one (clock change)
            // must not produce negative elapsed time.
            last_review: last_review.min(now),
        };
        let after = self.fsrs.next(before, now, rating).card;
        // Never schedule into the past, whatever the arithmetic says.
        let due = after.due.max(now + Duration::seconds(1));

        let tx = self.conn.transaction()?;
        tx.execute(
            "UPDATE cards SET state = ?2, due = ?3, stability = ?4, difficulty = ?5, elapsed_days = ?6, \
             scheduled_days = ?7, reps = ?8, lapses = ?9, last_review = ?10 WHERE id = ?1",
            params![
                card_id,
                after.state as i64,
                ts(due),
                after.stability,
                after.difficulty,
                after.elapsed_days,
                after.scheduled_days,
                after.reps,
                after.lapses,
                ts(now)
            ],
        )?;
        tx.execute(
            "INSERT INTO reviews (card_id, rating, reviewed_at, day, state_before, state_after, elapsed_days, \
             scheduled_days, due_after) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                card_id,
                rating as i64,
                ts(now),
                clock.today().to_string(),
                row.card.state.to_fsrs() as i64,
                after.state as i64,
                after.elapsed_days,
                after.scheduled_days,
                ts(due)
            ],
        )?;
        tx.commit()?;
        self.get_card(card_id)
    }

    pub fn stats(&self, clock: Clock, new_per_day: u32) -> Result<ReviewStats> {
        let today = clock.today();
        let new_cards = self.count(
            "SELECT COUNT(*) FROM cards WHERE active = 1 AND state = 0",
            [],
        )?;
        let mut stmt = self
            .conn
            .prepare("SELECT DISTINCT day FROM reviews ORDER BY day DESC LIMIT 4000")?;
        let days: Vec<NaiveDate> = stmt
            .query_map([], |row| row.get::<_, String>(0))?
            .filter_map(|day| day.ok()?.parse().ok())
            .collect();
        let mut streak = 0u32;
        let mut expected = match days.first() {
            Some(&latest) if latest == today => today,
            // Today is not over yet: yesterday's streak still stands.
            Some(&latest) if Some(latest) == today.pred_opt() => latest,
            _ => NaiveDate::MAX,
        };
        for day in days {
            if day != expected {
                break;
            }
            streak += 1;
            match expected.pred_opt() {
                Some(prev) => expected = prev,
                None => break,
            }
        }
        Ok(ReviewStats {
            due_now: self.count(
                "SELECT COUNT(*) FROM cards WHERE active = 1 AND state != 0 AND due <= ?1",
                params![ts(clock.now)],
            )?,
            new_available: new_cards.min(self.new_budget(clock, new_per_day)?),
            reviewed_today: self.count(
                "SELECT COUNT(*) FROM reviews WHERE day = ?1",
                params![today.to_string()],
            )?,
            total_cards: self.count("SELECT COUNT(*) FROM cards WHERE active = 1", [])?,
            streak_days: streak,
        })
    }

    /// Number of rows in the review log for a card.
    pub fn review_count(&self, card_id: &str) -> Result<u32> {
        self.count(
            "SELECT COUNT(*) FROM reviews WHERE card_id = ?1",
            params![card_id],
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::notes::parse_note;
    use chrono::TimeZone;
    use std::path::PathBuf;

    fn t0() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 3, 1, 12, 0, 0).unwrap()
    }

    fn note(id: &str, questions: &[&str]) -> ParsedNote {
        let mut body = format!("# Title of {id}\n\n## Flashcards\n");
        for q in questions {
            body.push_str(&format!("\nQ: {q}\nA: answer to {q}\n"));
        }
        parse_note(id, PathBuf::from(format!("/v/{id}.md")), &body)
    }

    fn store(notes: &[ParsedNote]) -> SrsStore {
        let mut store = SrsStore::in_memory().unwrap();
        store.sync(notes, t0()).unwrap();
        store
    }

    #[test]
    fn sync_adds_new_cards_due_now() {
        let notes = [
            note("concepts/a", &["q1", "q2"]),
            note("concepts/b", &["q3"]),
        ];
        let mut store = SrsStore::in_memory().unwrap();
        let report = store.sync(&notes, t0()).unwrap();
        assert_eq!(
            report,
            SyncReport {
                added: 3,
                ..Default::default()
            }
        );
        assert!(report.changed());
        // Idempotent.
        assert!(!store
            .sync(&notes, t0() + Duration::hours(1))
            .unwrap()
            .changed());

        let cards = store.cards_for_note("concepts/a").unwrap();
        assert_eq!(cards.len(), 2);
        assert_eq!(cards[0].question, "q1");
        assert_eq!(cards[0].state, CardState::New);
        assert_eq!(cards[0].due.as_deref(), Some("2026-03-01T12:00:00.000Z"));
        assert_eq!(cards[0].note_title, "Title of concepts/a");
        assert_eq!(
            (cards[0].reps, cards[0].lapses, cards[0].interval_days),
            (0, 0, 0.0)
        );
        let counts = store.card_counts(t0()).unwrap();
        assert_eq!(counts["concepts/a"], (2, 2));
        assert_eq!(counts["concepts/b"], (1, 1));
    }

    #[test]
    fn card_json_contract() {
        let store = store(&[note("concepts/a", &["q1"])]);
        let card = &store.cards_for_note("concepts/a").unwrap()[0];
        let json = serde_json::to_value(card).unwrap();
        for key in [
            "id",
            "noteId",
            "noteTitle",
            "question",
            "answer",
            "due",
            "state",
            "reps",
            "lapses",
            "intervalDays",
        ] {
            assert!(json.get(key).is_some(), "{key}");
        }
        assert_eq!(json["state"], "new");
        assert_eq!(json["noteId"], "concepts/a");
        let stats = serde_json::to_value(ReviewStats::default()).unwrap();
        for key in [
            "dueNow",
            "newAvailable",
            "reviewedToday",
            "totalCards",
            "streakDays",
        ] {
            assert!(stats.get(key).is_some(), "{key}");
        }
    }

    #[test]
    fn grading_schedules_with_fsrs() {
        let mut store = store(&[note("concepts/a", &["q1", "q2", "q3", "q4"])]);
        let ids: Vec<String> = store
            .cards_for_note("concepts/a")
            .unwrap()
            .into_iter()
            .map(|c| c.id)
            .collect();
        let clock = Clock::utc(t0());

        let good = store.grade(&ids[0], 3, clock).unwrap();
        assert_eq!(good.state, CardState::Learning);
        assert_eq!(good.reps, 1);
        let due = parse_ts(good.due.as_deref().unwrap()).unwrap();
        assert_eq!(due - t0(), Duration::minutes(10));
        assert!(good.interval_days > 0.0 && good.interval_days < 0.01);

        let easy = store.grade(&ids[1], 4, clock).unwrap();
        assert_eq!(easy.state, CardState::Review);
        assert!(easy.interval_days >= 1.0, "{}", easy.interval_days);

        let again = store.grade(&ids[2], 1, clock).unwrap();
        assert_eq!(again.state, CardState::Learning);
        assert_eq!(
            parse_ts(again.due.as_deref().unwrap()).unwrap() - t0(),
            Duration::minutes(1)
        );

        // Good twice graduates to review with a growing interval.
        let later = Clock::utc(t0() + Duration::minutes(10));
        let graduated = store.grade(&ids[0], 3, later).unwrap();
        assert_eq!(graduated.state, CardState::Review);
        assert_eq!(graduated.reps, 2);
        let first_interval = graduated.interval_days;
        assert!(first_interval >= 1.0);
        let due = parse_ts(graduated.due.as_deref().unwrap()).unwrap();
        let next = store.grade(&ids[0], 3, Clock::utc(due)).unwrap();
        assert!(next.interval_days > first_interval);

        // Forgetting a review card: relearning, one lapse.
        let due = parse_ts(next.due.as_deref().unwrap()).unwrap();
        let lapsed = store.grade(&ids[0], 1, Clock::utc(due)).unwrap();
        assert_eq!(lapsed.state, CardState::Relearning);
        assert_eq!(lapsed.lapses, 1);

        assert_eq!(store.review_count(&ids[0]).unwrap(), 4);
        assert_eq!(store.review_count(&ids[3]).unwrap(), 0);
    }

    #[test]
    fn grade_rejects_bad_input() {
        let mut store = store(&[note("concepts/a", &["q1"])]);
        let id = store.cards_for_note("concepts/a").unwrap()[0].id.clone();
        assert!(matches!(
            store.grade(&id, 0, Clock::utc(t0())),
            Err(Error::Invalid(_))
        ));
        assert!(matches!(
            store.grade(&id, 5, Clock::utc(t0())),
            Err(Error::Invalid(_))
        ));
        assert!(matches!(
            store.grade("missing", 3, Clock::utc(t0())),
            Err(Error::NotFound(_))
        ));
        assert_eq!(store.review_count(&id).unwrap(), 0);
    }

    #[test]
    fn due_queue_orders_due_cards_then_caps_new_cards() {
        let questions: Vec<String> = (0..10).map(|i| format!("q{i}")).collect();
        let refs: Vec<&str> = questions.iter().map(String::as_str).collect();
        let mut store = store(&[note("concepts/a", &refs)]);
        let ids: Vec<String> = store
            .cards_for_note("concepts/a")
            .unwrap()
            .into_iter()
            .map(|c| c.id)
            .collect();

        // All new: capped by the daily allowance, in note order.
        let queue = store.list_due(Clock::utc(t0()), 50, 4).unwrap();
        assert_eq!(
            queue
                .iter()
                .map(|c| c.question.as_str())
                .collect::<Vec<_>>(),
            ["q0", "q1", "q2", "q3"]
        );
        assert_eq!(store.list_due(Clock::utc(t0()), 2, 4).unwrap().len(), 2);
        assert!(store.list_due(Clock::utc(t0()), 0, 4).unwrap().is_empty());

        // Learn two: q1 "again" (due in 1 min), q0 "good" (due in 10 min).
        store.grade(&ids[0], 3, Clock::utc(t0())).unwrap();
        store.grade(&ids[1], 1, Clock::utc(t0())).unwrap();
        let soon = Clock::utc(t0() + Duration::minutes(30));
        let queue = store.list_due(soon, 50, 4).unwrap();
        // Due cards first, most overdue first; then only 2 more new today.
        assert_eq!(
            queue
                .iter()
                .map(|c| c.question.as_str())
                .collect::<Vec<_>>(),
            ["q1", "q0", "q2", "q3"]
        );
        // Not due yet: only the new ones.
        let queue = store
            .list_due(Clock::utc(t0() + Duration::seconds(30)), 50, 4)
            .unwrap();
        assert_eq!(
            queue
                .iter()
                .map(|c| c.question.as_str())
                .collect::<Vec<_>>(),
            ["q2", "q3"]
        );
        // Re-grading the same new card today does not eat more allowance.
        store.grade(&ids[1], 3, soon).unwrap();
        assert_eq!(store.stats(soon, 4).unwrap().new_available, 2);

        // The allowance resets the next day.
        let tomorrow = Clock::utc(t0() + Duration::days(1));
        let new_count = store
            .list_due(tomorrow, 50, 4)
            .unwrap()
            .iter()
            .filter(|c| c.state == CardState::New)
            .count();
        assert_eq!(new_count, 4);
    }

    #[test]
    fn day_boundary_follows_local_offset() {
        let mut store = store(&[note("concepts/a", &["q0", "q1", "q2"])]);
        let ids: Vec<String> = store
            .cards_for_note("concepts/a")
            .unwrap()
            .into_iter()
            .map(|c| c.id)
            .collect();
        // 23:30 local on Mar 1 in UTC-8 is 07:30 UTC on Mar 2.
        let offset = FixedOffset::west_opt(8 * 3600).unwrap();
        let late = Clock {
            now: Utc.with_ymd_and_hms(2026, 3, 2, 7, 30, 0).unwrap(),
            offset,
        };
        store.grade(&ids[0], 3, late).unwrap();
        assert_eq!(store.stats(late, 1).unwrap().new_available, 0);
        // One hour later it is Mar 2 locally: a new day.
        let after_midnight = Clock {
            now: late.now + Duration::hours(1),
            offset,
        };
        let stats = store.stats(after_midnight, 1).unwrap();
        assert_eq!(stats.new_available, 1);
        assert_eq!(stats.reviewed_today, 0);
        assert_eq!(stats.streak_days, 1);
    }

    #[test]
    fn stats_and_streak() {
        let mut store = store(&[note("concepts/a", &["q0", "q1", "q2", "q3", "q4"])]);
        let ids: Vec<String> = store
            .cards_for_note("concepts/a")
            .unwrap()
            .into_iter()
            .map(|c| c.id)
            .collect();
        let stats = store.stats(Clock::utc(t0()), 3).unwrap();
        assert_eq!(
            stats,
            ReviewStats {
                due_now: 0,
                new_available: 3,
                reviewed_today: 0,
                total_cards: 5,
                streak_days: 0
            }
        );

        // Review on three consecutive days.
        for (day, id) in ids.iter().enumerate().take(3) {
            store
                .grade(id, 3, Clock::utc(t0() + Duration::days(day as i64)))
                .unwrap();
        }
        let day2 = Clock::utc(t0() + Duration::days(2) + Duration::hours(1));
        let stats = store.stats(day2, 3).unwrap();
        assert_eq!(stats.streak_days, 3);
        assert_eq!(stats.reviewed_today, 1);
        assert_eq!(stats.new_available, 2);
        assert_eq!(stats.due_now, 3);
        assert_eq!(stats.total_cards, 5);

        // Next day without a review yet: streak stands. A day later: broken.
        assert_eq!(
            store
                .stats(Clock::utc(t0() + Duration::days(3)), 3)
                .unwrap()
                .streak_days,
            3
        );
        assert_eq!(
            store
                .stats(Clock::utc(t0() + Duration::days(4)), 3)
                .unwrap()
                .streak_days,
            0
        );
        // A gap restarts the count.
        store
            .grade(&ids[3], 3, Clock::utc(t0() + Duration::days(5)))
            .unwrap();
        assert_eq!(
            store
                .stats(Clock::utc(t0() + Duration::days(5)), 3)
                .unwrap()
                .streak_days,
            1
        );
    }

    #[test]
    fn removed_cards_leave_the_queue_but_keep_history() {
        let mut store = store(&[note("concepts/a", &["keep", "drop"])]);
        let cards = store.cards_for_note("concepts/a").unwrap();
        let drop_id = cards[1].id.clone();
        store.grade(&drop_id, 3, Clock::utc(t0())).unwrap();

        let report = store.sync(&[note("concepts/a", &["keep"])], t0()).unwrap();
        assert_eq!(report.removed, 1);
        let later = Clock::utc(t0() + Duration::days(30));
        assert_eq!(store.list_due(later, 50, 20).unwrap().len(), 1);
        assert_eq!(store.stats(later, 20).unwrap().total_cards, 1);
        assert_eq!(store.card_counts(later.now).unwrap()["concepts/a"], (1, 1));
        assert_eq!(store.review_count(&drop_id).unwrap(), 1);

        // The card comes back with its schedule.
        let report = store
            .sync(&[note("concepts/a", &["keep", "drop"])], t0())
            .unwrap();
        assert_eq!(report.restored, 1);
        let restored = store.get_card(&drop_id).unwrap();
        assert_eq!(restored.state, CardState::Learning);
        assert_eq!(restored.reps, 1);
    }

    #[test]
    fn edits_update_text_and_reworded_questions_become_new_cards() {
        let mut store = store(&[note("concepts/a", &["q1"])]);
        let id = store.cards_for_note("concepts/a").unwrap()[0].id.clone();
        store.grade(&id, 4, Clock::utc(t0())).unwrap();

        let mut edited = note("concepts/a", &["q1"]);
        edited.cards[0].answer = "a better answer".into();
        edited.title = "Renamed title".into();
        let report = store.sync(&[edited], t0()).unwrap();
        assert_eq!(
            report,
            SyncReport {
                updated: 1,
                ..Default::default()
            }
        );
        let card = store.get_card(&id).unwrap();
        assert_eq!(card.answer, "a better answer");
        assert_eq!(card.note_title, "Renamed title");
        assert_eq!(card.state, CardState::Review);

        let report = store
            .sync(&[note("concepts/a", &["q1 reworded"])], t0())
            .unwrap();
        assert_eq!((report.added, report.removed), (1, 1));
        let cards = store.cards_for_note("concepts/a").unwrap();
        assert_eq!(cards.len(), 1);
        assert_eq!(cards[0].state, CardState::New);
    }

    #[test]
    fn cards_follow_their_question_to_another_note() {
        let mut store = store(&[note("concepts/old-name", &["q1", "q2"])]);
        let old = store.cards_for_note("concepts/old-name").unwrap();
        store.grade(&old[0].id, 4, Clock::utc(t0())).unwrap();

        let report = store
            .sync(&[note("concepts/new-name", &["q1", "q2"])], t0())
            .unwrap();
        assert_eq!(
            report,
            SyncReport {
                moved: 2,
                ..Default::default()
            }
        );
        let moved = store.cards_for_note("concepts/new-name").unwrap();
        assert_eq!(moved.len(), 2);
        assert_ne!(moved[0].id, old[0].id);
        assert_eq!(moved[0].state, CardState::Review);
        assert_eq!(moved[0].reps, 1);
        assert_eq!(store.review_count(&moved[0].id).unwrap(), 1);
        assert!(store
            .cards_for_note("concepts/old-name")
            .unwrap()
            .is_empty());
        assert!(matches!(
            store.get_card(&old[0].id),
            Err(Error::NotFound(_))
        ));

        // Two notes legitimately asking the same question are separate cards.
        let report = store
            .sync(
                &[
                    note("concepts/new-name", &["q1", "q2"]),
                    note("concepts/other", &["q1"]),
                ],
                t0(),
            )
            .unwrap();
        assert_eq!(
            report,
            SyncReport {
                added: 1,
                ..Default::default()
            }
        );
    }

    #[test]
    fn persists_across_reopen() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(".postgrad/reviews.sqlite");
        let notes = [note("concepts/a", &["q1"])];
        let id = {
            let mut store = SrsStore::open(&path).unwrap();
            store.sync(&notes, t0()).unwrap();
            let id = store.cards_for_note("concepts/a").unwrap()[0].id.clone();
            store.grade(&id, 4, Clock::utc(t0())).unwrap();
            id
        };
        let mut store = SrsStore::open(&path).unwrap();
        assert!(!store.sync(&notes, t0()).unwrap().changed());
        assert_eq!(store.get_card(&id).unwrap().state, CardState::Review);
        assert_eq!(store.review_count(&id).unwrap(), 1);
    }
}
