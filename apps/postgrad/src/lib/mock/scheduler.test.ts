import { describe, expect, it } from "vitest";
import type { Card } from "../types";
import { computeStats, dueQueue, isDue, schedule, startOfDay, streakDays, type ReviewLogEntry } from "./scheduler";

const NOW = new Date(2026, 11, 27, 15, 0, 0).getTime();
const MIN = 60_000;
const DAY = 86_400_000;

const card = (over: Partial<Card> = {}): Card => ({
  id: "c1",
  noteId: "n",
  noteTitle: "N",
  question: "q",
  answer: "a",
  due: null,
  state: "new",
  reps: 0,
  lapses: 0,
  intervalDays: 0,
  ...over,
});
const dueIn = (c: Card) => Date.parse(c.due!) - NOW;

describe("schedule", () => {
  it("takes a new card through learning to review", () => {
    const again = schedule(card(), 1, NOW);
    expect(again).toMatchObject({ state: "learning", reps: 1, lapses: 0 });
    expect(dueIn(again)).toBe(1 * MIN);

    const good = schedule(card(), 3, NOW);
    expect(good.state).toBe("learning");
    expect(dueIn(good)).toBe(10 * MIN);

    const graduated = schedule(good, 3, NOW);
    expect(graduated).toMatchObject({ state: "review", intervalDays: 1, reps: 2 });
    expect(dueIn(graduated)).toBe(DAY);

    const easy = schedule(card(), 4, NOW);
    expect(easy).toMatchObject({ state: "review", intervalDays: 4 });
  });

  it("grows review intervals in rating order", () => {
    const base = card({ state: "review", intervalDays: 10, reps: 4, due: new Date(NOW - DAY).toISOString() });
    const hard = schedule(base, 2, NOW);
    const good = schedule(base, 3, NOW);
    const easy = schedule(base, 4, NOW);
    expect(hard.intervalDays).toBe(12);
    expect(good.intervalDays).toBe(25);
    expect(easy.intervalDays).toBe(35);
    expect(hard.intervalDays).toBeLessThan(good.intervalDays);
    expect(good.intervalDays).toBeLessThan(easy.intervalDays);
    for (const c of [hard, good, easy]) {
      expect(c.state).toBe("review");
      expect(dueIn(c)).toBe(c.intervalDays * DAY);
    }
  });

  it("always lengthens a short interval on Hard", () => {
    const base = card({ state: "review", intervalDays: 1 });
    expect(schedule(base, 2, NOW).intervalDays).toBe(2);
  });

  it("records a lapse and relearns", () => {
    const base = card({ state: "review", intervalDays: 10, reps: 4, lapses: 1 });
    const lapsed = schedule(base, 1, NOW);
    expect(lapsed).toMatchObject({ state: "relearning", lapses: 2, intervalDays: 4, reps: 5 });
    expect(dueIn(lapsed)).toBe(10 * MIN);
    const back = schedule(lapsed, 3, NOW);
    expect(back).toMatchObject({ state: "review", intervalDays: 4, lapses: 2 });
    expect(schedule(lapsed, 1, NOW).state).toBe("relearning");
  });

  it("does not mutate its input", () => {
    const c = card();
    schedule(c, 3, NOW);
    expect(c).toEqual(card());
  });
});

describe("queue and stats", () => {
  const cards: Card[] = [
    card({ id: "new1" }),
    card({ id: "new2" }),
    card({ id: "new3" }),
    card({ id: "due-old", state: "review", intervalDays: 3, due: new Date(NOW - 2 * DAY).toISOString() }),
    card({ id: "due-recent", state: "learning", due: new Date(NOW - MIN).toISOString() }),
    card({ id: "later", state: "review", intervalDays: 9, due: new Date(NOW + DAY).toISOString() }),
  ];

  it("isDue ignores new and future cards", () => {
    expect(cards.filter((c) => isDue(c, NOW)).map((c) => c.id)).toEqual(["due-old", "due-recent"]);
  });

  it("queues most-overdue first, then new cards within the daily allowance", () => {
    expect(dueQueue(cards, [], 2, 50, NOW).map((c) => c.id)).toEqual(["due-old", "due-recent", "new1", "new2"]);
    expect(dueQueue(cards, [], 0, 50, NOW).map((c) => c.id)).toEqual(["due-old", "due-recent"]);
    expect(dueQueue(cards, [], 10, 1, NOW).map((c) => c.id)).toEqual(["due-old"]);
  });

  it("counts new cards already introduced today against the allowance", () => {
    const log: ReviewLogEntry[] = [
      { at: NOW - MIN, cardId: "x", wasNew: true },
      { at: NOW - 2 * DAY, cardId: "y", wasNew: true }, // another day: does not count
      { at: NOW - 2 * MIN, cardId: "z", wasNew: false },
    ];
    expect(dueQueue(cards, log, 2, 50, NOW).filter((c) => c.state === "new")).toHaveLength(1);
    const stats = computeStats(cards, log, new Set(), 2, NOW);
    expect(stats).toEqual({ dueNow: 2, newAvailable: 1, reviewedToday: 2, totalCards: 6, streakDays: 1 });
  });

  it("computes streaks across days", () => {
    const day = (n: number) => startOfDay(NOW - n * DAY);
    expect(streakDays(new Set([day(0), day(1), day(2)]), NOW)).toBe(3);
    expect(streakDays(new Set([day(1), day(2)]), NOW)).toBe(2); // today not reviewed yet: streak still alive
    expect(streakDays(new Set([day(2), day(3)]), NOW)).toBe(0);
    expect(streakDays(new Set(), NOW)).toBe(0);
  });
});
