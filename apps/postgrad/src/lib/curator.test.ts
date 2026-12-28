import { describe, expect, it } from "vitest";
import { contextNotes, curatorExamples, pruneSelected, sessionKind, sessionsOfKind, toggleSelected } from "./curator";
import { emptyTutorState, needsRetry, tutorReducer, type TutorAction } from "./tutor";
import type { TutorSession } from "./types";

const nodes = [
  { id: "concepts/a", title: "A" },
  { id: "concepts/b", title: "B" },
  { id: "concepts/c", title: "C" },
];

const session = (over: Partial<TutorSession> = {}): TutorSession => ({
  id: "s1",
  kind: "tutor",
  title: "Entropy",
  topic: "Entropy",
  noteIds: [],
  agent: "claude",
  createdAt: "2026-12-27T10:00:00Z",
  updatedAt: "2026-12-27T10:00:00Z",
  status: "idle",
  targetLevel: 4,
  skills: [],
  overall: 0,
  completed: false,
  error: null,
  ...over,
});

describe("session kinds", () => {
  it("treats a missing kind as a tutor session", () => {
    expect(sessionKind({ kind: "curator" })).toBe("curator");
    expect(sessionKind({ kind: "tutor" })).toBe("tutor");
    expect(sessionKind({})).toBe("tutor");
    expect(sessionKind({ kind: null })).toBe("tutor");
    expect(sessionKind({ kind: "something-else" as never })).toBe("tutor");
  });

  it("splits a mixed list: the Tutor screen gets tutor sessions, the graph chat gets curator chats", () => {
    const legacy = { ...session({ id: "old" }), kind: undefined } as unknown as TutorSession;
    const list = [session({ id: "t1" }), session({ id: "c1", kind: "curator" }), legacy, session({ id: "c2", kind: "curator" })];
    expect(sessionsOfKind(list, "tutor").map((s) => s.id)).toEqual(["t1", "old"]);
    expect(sessionsOfKind(list, "curator").map((s) => s.id)).toEqual(["c1", "c2"]);
    expect(sessionsOfKind([], "curator")).toEqual([]);
  });

  it("the store gives a session without a kind the tutor kind", () => {
    const legacy = { ...session({ id: "old" }), kind: undefined } as unknown as TutorSession;
    const state = tutorReducer(emptyTutorState, { type: "sessions", sessions: [legacy, session({ id: "c1", kind: "curator" })] });
    expect(state.sessions.map((s) => [s.id, s.kind]).sort()).toEqual([
      ["c1", "curator"],
      ["old", "tutor"],
    ]);
  });

  it("a new graph chat waits for the user; a new tutor session waits for the tutor", () => {
    expect(needsRetry(session({ kind: "curator" }), [], true)).toBe(false);
    expect(needsRetry(session({ kind: "tutor" }), [], true)).toBe(true);
    const asked = [{ id: "m1", role: "user" as const, text: "merge", createdAt: "" }];
    expect(needsRetry(session({ kind: "curator" }), asked, true)).toBe(true); // stopped before the reply
    expect(needsRetry(session({ kind: "curator", status: "failed" }), asked, true)).toBe(true);
    expect(needsRetry(session({ kind: "curator", status: "thinking" }), asked, true)).toBe(false);
  });
});

describe("context notes for the graph chat", () => {
  it("sends the open note first, then the selected nodes in the order they were picked", () => {
    expect(contextNotes("concepts/b", ["concepts/c", "concepts/a"], nodes).map((n) => n.id)).toEqual(["concepts/b", "concepts/c", "concepts/a"]);
    expect(contextNotes(null, ["concepts/c"], nodes)).toEqual([{ id: "concepts/c", title: "C" }]);
    expect(contextNotes(null, [], nodes)).toEqual([]);
  });

  it("lists a note once when it is both open and selected", () => {
    expect(contextNotes("concepts/a", ["concepts/a", "concepts/b"], nodes).map((n) => n.id)).toEqual(["concepts/a", "concepts/b"]);
  });

  it("drops notes that are no longer in the graph", () => {
    expect(contextNotes("concepts/merged-away", ["concepts/deleted", "concepts/a"], nodes).map((n) => n.id)).toEqual(["concepts/a"]);
  });

  it("leaves out an open note the user removed, unless they then select it", () => {
    expect(contextNotes("concepts/a", ["concepts/b"], nodes, "concepts/a").map((n) => n.id)).toEqual(["concepts/b"]);
    expect(contextNotes("concepts/a", ["concepts/b", "concepts/a"], nodes, "concepts/a").map((n) => n.id)).toEqual(["concepts/a", "concepts/b"]);
    // Dismissing one note does not hide another that is opened later.
    expect(contextNotes("concepts/c", [], nodes, "concepts/a").map((n) => n.id)).toEqual(["concepts/c"]);
  });

  it("toggles and prunes the selection", () => {
    expect(toggleSelected([], "a")).toEqual(["a"]);
    expect(toggleSelected(["a", "b"], "a")).toEqual(["b"]);
    expect(toggleSelected(["a"], "b")).toEqual(["a", "b"]);
    const kept = ["concepts/a", "concepts/b"];
    expect(pruneSelected(kept, nodes)).toBe(kept); // unchanged → same array, no re-render
    expect(pruneSelected(["concepts/a", "concepts/x"], nodes)).toEqual(["concepts/a"]);
  });

  it("writes the example requests around the notes in context", () => {
    const none = curatorExamples([]);
    expect(none.map((e) => e.label)).toEqual(["Merge the two notes about …", "Find notes that overlap and suggest merges", "Delete the note …", "Split … into smaller notes", "Add links between …", "Retitle …"]);
    const one = curatorExamples([{ id: "concepts/a", title: "A" }]);
    expect(one.find((e) => e.label === "Delete this note")?.text).toBe("Delete [[A]].");
    expect(one.find((e) => e.label.startsWith("Retitle"))?.text).toBe("Retitle [[A]] to ");
    const two = curatorExamples(nodes.slice(0, 2));
    expect(two[0]).toEqual({ label: "Merge “A” and “B”", text: "Merge [[A]] and [[B]] into one note." });
    expect(two.find((e) => e.label === "Delete these notes")?.text).toBe("Delete [[A]] and [[B]].");
  });
});

describe("activity lines in the conversation store", () => {
  const run = (actions: TutorAction[]) => actions.reduce(tutorReducer, emptyTutorState);
  const thinking = session({ id: "c1", kind: "curator", status: "thinking" });
  const line = (l: string): TutorAction => ({ type: "activity", sessionId: "c1", line: l });

  it("keeps the latest few while the agent works", () => {
    const s = run([{ type: "session", session: thinking }, line("Reading a.md"), line("  "), line("Reading b.md"), line("Editing a.md"), line("Editing c.md"), line("Moving b.md to .trash/")]);
    expect(s.activity.c1).toEqual(["Reading b.md", "Editing a.md", "Editing c.md", "Moving b.md to .trash/"]);
  });

  it("discards them when the reply arrives, and when the turn ends any other way", () => {
    const working = run([{ type: "session", session: thinking }, line("Reading a.md")]);
    const replied = tutorReducer(working, { type: "message", sessionId: "c1", message: { id: "m2", role: "tutor", text: "Done.", createdAt: "" } });
    expect(replied.activity.c1).toBeUndefined();
    // The user's own message does not clear them.
    expect(tutorReducer(working, { type: "message", sessionId: "c1", message: { id: "m1", role: "user", text: "merge", createdAt: "" } }).activity.c1).toEqual(["Reading a.md"]);
    for (const status of ["idle", "failed"] as const) {
      const ended = tutorReducer(working, { type: "session", session: { ...thinking, status } });
      expect(ended.activity.c1, status).toBeUndefined();
      // A straggler after the turn is over is ignored.
      expect(tutorReducer(ended, line("Editing a.md")).activity.c1).toBeUndefined();
    }
    expect(tutorReducer(working, { type: "deleted", id: "c1" }).activity.c1).toBeUndefined();
  });
});
