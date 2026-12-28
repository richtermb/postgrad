import { describe, expect, it } from "vitest";
import {
  BEGIN_TEXT,
  emptyTutorState,
  levelLabel,
  masteryByNote,
  masteryFraction,
  needsRetry,
  notesWithTag,
  overallProgress,
  retryText,
  teachNoteIds,
  tutorReducer,
  visibleMessages,
  type TutorAction,
  type TutorState,
} from "./tutor";
import type { Graph, GraphNode, TutorMessage, TutorSession } from "./types";

const session = (over: Partial<TutorSession> = {}): TutorSession => ({
  id: "s1",
  kind: "tutor",
  title: "Entropy",
  topic: "Entropy",
  noteIds: [],
  agent: "claude",
  createdAt: "2026-12-27T10:00:00.000Z",
  updatedAt: "2026-12-27T10:00:00.000Z",
  status: "idle",
  targetLevel: 4,
  skills: [
    { name: "A", level: 2, note: "concepts/a", focus: true },
    { name: "B", level: 3, note: null, focus: false },
  ],
  overall: 0.625,
  completed: false,
  error: null,
  ...over,
});
const msg = (id: string, role: TutorMessage["role"], text = id): TutorMessage => ({ id, role, text, createdAt: "2026-12-27T10:00:00.000Z" });
const run = (actions: TutorAction[], from: TutorState = emptyTutorState) => actions.reduce(tutorReducer, from);

describe("tutor reducer: deltas and messages", () => {
  it("replaces the draft with each cumulative delta instead of appending", () => {
    const s = run([
      { type: "session", session: session({ status: "thinking" }) },
      { type: "delta", sessionId: "s1", messageId: "m1", text: "What" },
      { type: "delta", sessionId: "s1", messageId: "m1", text: "What does" },
      { type: "delta", sessionId: "s1", messageId: "m1", text: "What does entropy count?" },
    ]);
    expect(s.drafts.s1).toEqual({ messageId: "m1", text: "What does entropy count?" });
    expect(s.threads.s1).toBeUndefined();
  });

  it("drops the draft when the final message with the same id arrives, and ignores late deltas for it", () => {
    let s = run([
      { type: "session", session: session({ status: "thinking" }) },
      { type: "message", sessionId: "s1", message: msg("u1", "user") },
      { type: "delta", sessionId: "s1", messageId: "m1", text: "Partial" },
    ]);
    expect(s.drafts.s1?.text).toBe("Partial");
    s = run([{ type: "message", sessionId: "s1", message: msg("m1", "tutor", "Final text") }], s);
    expect(s.drafts.s1).toBeUndefined();
    expect(s.threads.s1?.messages.map((m) => m.text)).toEqual(["u1", "Final text"]);
    const late = tutorReducer(s, { type: "delta", sessionId: "s1", messageId: "m1", text: "Partial again" });
    expect(late).toBe(s);
  });

  it("does not duplicate a message delivered both by the command result and by the event", () => {
    const s = run([
      { type: "message", sessionId: "s1", message: msg("u1", "user", "hello") },
      { type: "message", sessionId: "s1", message: msg("u1", "user", "hello") },
    ]);
    expect(s.threads.s1?.messages).toHaveLength(1);
  });

  it("a user message does not clear the tutor's draft; a stopped turn does, and its late deltas stay dropped", () => {
    let s = run([
      { type: "session", session: session({ status: "thinking" }) },
      { type: "delta", sessionId: "s1", messageId: "m1", text: "Half a" },
      { type: "message", sessionId: "s1", message: msg("u1", "user") },
    ]);
    expect(s.drafts.s1?.text).toBe("Half a");
    s = tutorReducer(s, { type: "session", session: session({ status: "idle" }) });
    expect(s.drafts.s1).toBeUndefined();
    expect(tutorReducer(s, { type: "delta", sessionId: "s1", messageId: "m1", text: "Half a reply" })).toBe(s);
    // The next turn streams under a new message id and is shown again.
    s = run(
      [
        { type: "session", session: session({ status: "thinking" }) },
        { type: "delta", sessionId: "s1", messageId: "m2", text: "Fresh" },
      ],
      s,
    );
    expect(s.drafts.s1).toEqual({ messageId: "m2", text: "Fresh" });
  });

  it("merges a fetched history with messages that arrived by event while it was loading", () => {
    const s = run([
      { type: "message", sessionId: "s1", message: msg("m3", "tutor") },
      { type: "delta", sessionId: "s1", messageId: "m2", text: "stale" },
      { type: "thread", session: session(), messages: [msg("m1", "tutor"), msg("u1", "user"), msg("m2", "tutor")] },
    ]);
    expect(s.threads.s1?.loaded).toBe(true);
    expect(s.threads.s1?.messages.map((m) => m.id)).toEqual(["m1", "u1", "m2", "m3"]);
    expect(s.drafts.s1).toBeUndefined();
  });

  it("records level changes, up and down, with a fresh sequence number each time", () => {
    let s = run([{ type: "session", session: session() }]);
    expect(s.changes.s1).toBeUndefined();
    const up = session({ skills: [{ name: "A", level: 3, note: "concepts/a", focus: true }, { name: "B", level: 3, note: null, focus: false }] });
    s = tutorReducer(s, { type: "session", session: up });
    expect(s.changes.s1).toEqual({ A: { from: 2, to: 3, seq: 1 } });
    const down = session({ skills: [{ name: "A", level: 3, note: "concepts/a", focus: false }, { name: "B", level: 2, note: null, focus: true }] });
    s = tutorReducer(s, { type: "session", session: down });
    expect(s.changes.s1?.B).toEqual({ from: 3, to: 2, seq: 2 });
    expect(s.changes.s1?.A?.seq).toBe(1);
    // A focus-only change is not a level change.
    const same = tutorReducer(s, { type: "session", session: { ...down, updatedAt: "2026-12-27T10:05:00.000Z" } });
    expect(same.changes).toBe(s.changes);
  });

  it("keeps sessions newest first and forgets everything about a deleted one", () => {
    let s = run([
      { type: "sessions", sessions: [session({ id: "old", updatedAt: "2026-12-20T10:00:00.000Z" }), session({ id: "new", updatedAt: "2026-12-27T09:00:00.000Z" })] },
      { type: "session", session: session({ id: "old", updatedAt: "2026-12-27T12:00:00.000Z", status: "thinking" }) },
      { type: "delta", sessionId: "old", messageId: "m", text: "x" },
      { type: "message", sessionId: "old", message: msg("u", "user") },
    ]);
    expect(s.sessions.map((x) => x.id)).toEqual(["old", "new"]);
    // A stale list must not overwrite a newer session delivered by event.
    s = tutorReducer(s, { type: "sessions", sessions: [session({ id: "old", updatedAt: "2026-12-20T10:00:00.000Z" })] });
    expect(s.sessions[0]?.status).toBe("thinking");
    s = tutorReducer(s, { type: "deleted", id: "old" });
    expect(s.sessions.map((x) => x.id)).toEqual(["new"]);
    expect(s.threads.old).toBeUndefined();
    expect(s.drafts.old).toBeUndefined();
  });
});

describe("conversation helpers", () => {
  it("shows a resent user message once", () => {
    const shown = visibleMessages([msg("m1", "tutor"), msg("u1", "user", "It counts microstates"), msg("u2", "user", "It counts microstates "), msg("m2", "tutor"), msg("u3", "user", "It counts microstates")]);
    expect(shown.map((m) => m.id)).toEqual(["m1", "u2", "m2", "u3"]);
  });

  it("knows when a turn needs a retry and what to resend", () => {
    const history = [msg("m1", "tutor"), msg("u1", "user", "my answer")];
    expect(needsRetry(session({ status: "failed" }), history, true)).toBe(true);
    expect(needsRetry(session({ status: "thinking" }), history, true)).toBe(false);
    expect(needsRetry(session(), history, true)).toBe(true); // stopped: the user's message has no reply
    expect(needsRetry(session(), history, false)).toBe(false); // history not loaded yet: don't guess
    expect(needsRetry(session(), [msg("m1", "tutor")], true)).toBe(false);
    expect(needsRetry(session(), [], true)).toBe(true); // the first turn never produced anything
    expect(needsRetry(session({ completed: true }), [msg("u", "user")], true)).toBe(false);
    expect(retryText(history)).toBe("my answer");
    expect(retryText([])).toBe(BEGIN_TEXT);
    expect(retryText([msg("m1", "tutor")])).toBe(BEGIN_TEXT);
  });
});

describe("levels and mastery", () => {
  it("measures progress toward the target, not past it", () => {
    expect(overallProgress([], 4)).toBe(0);
    expect(overallProgress([{ level: 2 }, { level: 4 }], 4)).toBe(0.75);
    expect(overallProgress([{ level: 5 }, { level: 5 }], 4)).toBe(1);
    expect(overallProgress([{ level: 4 }, { level: 5 }], 5)).toBe(0.9);
    expect(levelLabel(0)).toBe("Unaware");
    expect(levelLabel(4)).toBe("Can do independently");
    expect(levelLabel(9)).toBe("Can teach it");
  });

  it("shapes mastery for the graph arc", () => {
    expect(masteryFraction(null)).toBeNull();
    expect(masteryFraction(undefined)).toBeNull(); // a backend that does not send the field yet
    expect(masteryFraction(Number.NaN)).toBeNull();
    expect(masteryFraction(0)).toBe(0);
    expect(masteryFraction(3)).toBe(0.6);
    expect(masteryFraction(5)).toBe(1);
    expect(masteryFraction(7)).toBe(1);
    expect(masteryFraction(-1)).toBe(0);
  });

  it("takes the highest level any session recorded for a note", () => {
    const m = masteryByNote([
      session({ skills: [{ name: "A", level: 2, note: "concepts/a", focus: false }, { name: "free", level: 5, note: null, focus: false }] }),
      session({ skills: [{ name: "A", level: 4, note: "concepts/a", focus: false }, { name: "B", level: 0, note: "concepts/b", focus: false }] }),
      session({ skills: [{ name: "A", level: 3, note: "concepts/a", focus: false }] }),
    ]);
    expect([...m.entries()]).toEqual([
      ["concepts/a", 4],
      ["concepts/b", 0],
    ]);
  });
});

describe("choosing notes for a session", () => {
  const node = (id: string, over: Partial<GraphNode> = {}): GraphNode => ({ id, title: id, kind: "concept", tags: [], cardCount: 0, dueCards: 0, degree: 1, mastery: null, ...over });
  const graph: Graph = {
    nodes: [node("a", { tags: ["x"] }), node("b", { degree: 5, tags: ["x"] }), node("c", { degree: 2 }), node("s", { kind: "source", tags: ["x", "y"] }), node("d")],
    edges: [
      { source: "a", target: "c" },
      { source: "b", target: "a" },
      { source: "s", target: "a" },
      { source: "c", target: "d" },
    ],
  };

  it("teaches a note with its directly linked concepts, in either direction, best-connected first", () => {
    expect(teachNoteIds(graph, "a")).toEqual(["a", "b", "c"]);
    expect(teachNoteIds(graph, "a", 1)).toEqual(["a", "b"]);
    expect(teachNoteIds(graph, "d")).toEqual(["d", "c"]);
    expect(teachNoteIds(null, "a")).toEqual(["a"]);
  });

  it("picks concept notes for a tag, falling back to sources when a tag has nothing else", () => {
    expect(notesWithTag(graph, "x")).toEqual(["b", "a"]);
    expect(notesWithTag(graph, "y")).toEqual(["s"]);
    expect(notesWithTag(graph, "none")).toEqual([]);
  });
});
