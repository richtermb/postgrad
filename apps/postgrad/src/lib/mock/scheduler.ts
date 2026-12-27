import type { Card, Rating, ReviewStats } from "../types";

/**
 * A small SM-2-flavoured scheduler for the mock backend. The real app schedules in Rust; this
 * only needs to be plausible and self-consistent so the review UI can be exercised end to end.
 */

const MIN = 60_000;
const DAY = 86_400_000;

export const LEARN_AGAIN_MIN = 1;
export const LEARN_HARD_MIN = 6;
export const RELEARN_MIN = 10;
export const GRADUATE_DAYS = 1;
export const EASY_DAYS = 4;

export function schedule(card: Card, rating: Rating, now: number): Card {
  const next: Card = { ...card, reps: card.reps + 1 };
  const inMinutes = (m: number) => new Date(now + m * MIN).toISOString();
  const inDays = (d: number) => new Date(now + d * DAY).toISOString();
  const toReview = (days: number) => {
    next.state = "review";
    next.intervalDays = Math.max(1, Math.round(days));
    next.due = inDays(next.intervalDays);
  };

  if (card.state === "review") {
    const prev = Math.max(1, card.intervalDays);
    if (rating === 1) {
      next.state = "relearning";
      next.lapses = card.lapses + 1;
      next.intervalDays = Math.max(1, Math.round(prev * 0.4));
      next.due = inMinutes(RELEARN_MIN);
    } else if (rating === 2) toReview(Math.max(prev + 1, prev * 1.2));
    else if (rating === 3) toReview(Math.max(prev + 1, prev * 2.5));
    else toReview(Math.max(prev + 2, prev * 3.5));
    return next;
  }

  if (card.state === "relearning") {
    if (rating === 1) next.due = inMinutes(RELEARN_MIN);
    else if (rating === 2) next.due = inMinutes(RELEARN_MIN * 2);
    else toReview(rating === 4 ? Math.max(2, card.intervalDays * 1.5) : Math.max(1, card.intervalDays));
    return next;
  }

  // new or learning
  if (rating === 1) {
    next.state = "learning";
    next.intervalDays = 0;
    next.due = inMinutes(LEARN_AGAIN_MIN);
  } else if (rating === 2) {
    next.state = "learning";
    next.intervalDays = 0;
    next.due = inMinutes(LEARN_HARD_MIN);
  } else if (rating === 3) {
    if (card.state === "new") {
      // first "Good" on a new card: one more short step before it graduates
      next.state = "learning";
      next.intervalDays = 0;
      next.due = inMinutes(RELEARN_MIN);
    } else toReview(GRADUATE_DAYS);
  } else toReview(EASY_DAYS);
  return next;
}

export function isDue(card: Card, now: number): boolean {
  return card.state !== "new" && card.due !== null && Date.parse(card.due) <= now;
}

export function startOfDay(t: number): number {
  const d = new Date(t);
  d.setHours(0, 0, 0, 0);
  return d.getTime();
}

export type ReviewLogEntry = { at: number; cardId: string; wasNew: boolean };

export function newIntroducedToday(log: readonly ReviewLogEntry[], now: number): number {
  const sod = startOfDay(now);
  return log.filter((e) => e.wasNew && e.at >= sod).length;
}

/** Consecutive days (ending today, or yesterday if nothing reviewed yet today) with a review. */
export function streakDays(reviewDays: ReadonlySet<number>, now: number): number {
  let day = startOfDay(now);
  if (!reviewDays.has(day)) day = startOfDay(day - 1);
  let n = 0;
  while (reviewDays.has(day)) {
    n++;
    day = startOfDay(day - 1);
  }
  return n;
}

export function computeStats(
  cards: readonly Card[],
  log: readonly ReviewLogEntry[],
  extraReviewDays: ReadonlySet<number>,
  newCardsPerDay: number,
  now: number,
): ReviewStats {
  const sod = startOfDay(now);
  const days = new Set(extraReviewDays);
  for (const e of log) days.add(startOfDay(e.at));
  const newCount = cards.filter((c) => c.state === "new").length;
  return {
    dueNow: cards.filter((c) => isDue(c, now)).length,
    newAvailable: Math.max(0, Math.min(newCount, newCardsPerDay - newIntroducedToday(log, now))),
    reviewedToday: log.filter((e) => e.at >= sod).length,
    totalCards: cards.length,
    streakDays: streakDays(days, now),
  };
}

/** Due cards first (most overdue first), then new cards up to today's remaining allowance. */
export function dueQueue(
  cards: readonly Card[],
  log: readonly ReviewLogEntry[],
  newCardsPerDay: number,
  limit: number,
  now: number,
): Card[] {
  const due = cards
    .filter((c) => isDue(c, now))
    .sort((a, b) => Date.parse(a.due ?? "") - Date.parse(b.due ?? ""));
  const allowance = Math.max(0, newCardsPerDay - newIntroducedToday(log, now));
  const fresh = cards.filter((c) => c.state === "new").slice(0, allowance);
  return [...due, ...fresh].slice(0, Math.max(0, limit));
}
