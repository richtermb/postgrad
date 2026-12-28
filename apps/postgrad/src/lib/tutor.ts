import { ACTIVITY_LINES, sessionKind } from "./curator";
import { buildAdjacency } from "./graph";
import type { Graph, TutorMessage, TutorSession, TutorSkill } from "./types";

/** Pure tutor logic shared by the store, the Tutor screen, the graph and the mock backend. */

export const LEVELS = ["Unaware", "Heard of it", "Can follow along", "Can do with help", "Can do independently", "Can teach it"] as const;
export const MAX_LEVEL = 5;
export const DEFAULT_TARGET = 4;

export function clampLevel(level: number): number {
  return Number.isFinite(level) ? Math.min(MAX_LEVEL, Math.max(0, Math.round(level))) : 0;
}

export function levelLabel(level: number): string {
  return LEVELS[clampLevel(level)] ?? LEVELS[0];
}

/** Progress toward the target, 0..1: each subskill counts up to the target level and no further. */
export function overallProgress(skills: readonly Pick<TutorSkill, "level">[], targetLevel: number): number {
  const target = Math.max(1, clampLevel(targetLevel));
  if (skills.length === 0) return 0;
  const sum = skills.reduce((s, k) => s + Math.min(target, clampLevel(k.level)), 0);
  return sum / (target * skills.length);
}

/** Fraction of a full ring to draw for a note's mastery (0–5), or null when it was never tutored. */
export function masteryFraction(mastery: number | null | undefined): number | null {
  if (mastery === null || mastery === undefined || !Number.isFinite(mastery)) return null;
  return Math.min(MAX_LEVEL, Math.max(0, mastery)) / MAX_LEVEL;
}

/** Highest level recorded per note across sessions (how the backend derives `mastery`). */
export function masteryByNote(sessions: readonly Pick<TutorSession, "skills">[]): Map<string, number> {
  const m = new Map<string, number>();
  for (const s of sessions)
    for (const k of s.skills) {
      if (!k.note) continue;
      const level = clampLevel(k.level);
      if (level > (m.get(k.note) ?? -1)) m.set(k.note, level);
    }
  return m;
}

/**
 * Notes for a "Teach me this" session: the note itself, then the concept notes it is directly
 * linked with (either direction), best-connected first.
 */
export function teachNoteIds(graph: Graph | null, noteId: string, cap = 9): string[] {
  if (!graph) return [noteId];
  const byId = new Map(graph.nodes.map((n) => [n.id, n]));
  const neighbours = [...(buildAdjacency(graph.edges).get(noteId) ?? [])]
    .map((id) => byId.get(id))
    .filter((n): n is NonNullable<typeof n> => !!n && n.kind === "concept" && n.id !== noteId)
    .sort((a, b) => b.degree - a.degree || a.title.localeCompare(b.title));
  return [noteId, ...neighbours.slice(0, cap).map((n) => n.id)];
}

/** Concept notes carrying a tag (falling back to every note with it), best-connected first. */
export function notesWithTag(graph: Graph | null, tag: string): string[] {
  if (!graph) return [];
  const tagged = graph.nodes.filter((n) => n.tags.includes(tag));
  const concepts = tagged.filter((n) => n.kind === "concept");
  return (concepts.length ? concepts : tagged).sort((a, b) => b.degree - a.degree || a.title.localeCompare(b.title)).map((n) => n.id);
}

// ── Conversation state ───────────────────────────────────────────────────────────────────

export type TutorDraft = { messageId: string; text: string };
/** A subskill whose level just changed: `seq` restarts the highlight animation. */
export type LevelChange = { from: number; to: number; seq: number };
export type TutorThread = { loaded: boolean; messages: TutorMessage[] };

export type TutorState = {
  /** Newest first. */
  sessions: TutorSession[];
  /** True once the session list has been fetched. */
  listed: boolean;
  threads: Record<string, TutorThread>;
  /** The tutor message being generated, per session. */
  drafts: Record<string, TutorDraft>;
  /** Latest level change per session and subskill name. */
  changes: Record<string, Record<string, LevelChange>>;
  /** Per session, the id of a message whose generation was abandoned; late deltas for it are dropped. */
  abandoned: Record<string, string>;
  /** Per session, the latest few progress lines of the turn in flight (`tutor:activity`). */
  activity: Record<string, string[]>;
  seq: number;
};

export type TutorAction =
  | { type: "sessions"; sessions: TutorSession[] }
  | { type: "session"; session: TutorSession }
  | { type: "thread"; session: TutorSession; messages: TutorMessage[] }
  | { type: "delta"; sessionId: string; messageId: string; text: string }
  | { type: "message"; sessionId: string; message: TutorMessage }
  | { type: "activity"; sessionId: string; line: string }
  | { type: "deleted"; id: string };

export const emptyTutorState: TutorState = { sessions: [], listed: false, threads: {}, drafts: {}, changes: {}, abandoned: {}, activity: {}, seq: 0 };

function sortSessions(list: TutorSession[]): TutorSession[] {
  return list.sort((a, b) => Date.parse(b.updatedAt) - Date.parse(a.updatedAt) || Date.parse(b.createdAt) - Date.parse(a.createdAt));
}

function without<T>(rec: Record<string, T>, key: string): Record<string, T> {
  if (!(key in rec)) return rec;
  const { [key]: _drop, ...rest } = rec;
  return rest;
}

function upsertSession(state: TutorState, incoming: TutorSession): TutorState {
  // Sessions saved before the graph chat existed have no kind: they are tutor sessions.
  const session: TutorSession = incoming.kind === sessionKind(incoming) ? incoming : { ...incoming, kind: sessionKind(incoming) };
  const prev = state.sessions.find((s) => s.id === session.id);
  let { changes, seq, drafts, abandoned, activity } = state;
  if (prev) {
    const before = new Map(prev.skills.map((k) => [k.name, k.level]));
    let mine = changes[session.id];
    for (const k of session.skills) {
      const from = before.get(k.name);
      if (from === undefined || from === k.level) continue;
      mine = { ...mine, [k.name]: { from, to: k.level, seq: ++seq } };
    }
    if (mine && mine !== changes[session.id]) changes = { ...changes, [session.id]: mine };
  }
  // A turn that is over (finished, failed or cancelled) leaves no message in progress.
  const draft = drafts[session.id];
  if (session.status !== "thinking" && draft) {
    drafts = without(drafts, session.id);
    abandoned = { ...abandoned, [session.id]: draft.messageId };
  }
  if (session.status !== "thinking") activity = without(activity, session.id);
  const sessions = sortSessions([session, ...state.sessions.filter((s) => s.id !== session.id)]);
  return { ...state, sessions, changes, drafts, abandoned, activity, seq };
}

function mergeMessages(base: readonly TutorMessage[], extra: readonly TutorMessage[]): TutorMessage[] {
  const out = [...base];
  const index = new Map(out.map((m, i) => [m.id, i]));
  for (const m of extra) {
    const i = index.get(m.id);
    if (i === undefined) {
      index.set(m.id, out.length);
      out.push(m);
    } else out[i] = m;
  }
  return out;
}

export function tutorReducer(state: TutorState, action: TutorAction): TutorState {
  switch (action.type) {
    case "sessions": {
      // Keep anything newer that arrived by event while the list was loading.
      let next: TutorState = { ...state, listed: true };
      for (const s of action.sessions) {
        const have = state.sessions.find((x) => x.id === s.id);
        if (!have || Date.parse(have.updatedAt) <= Date.parse(s.updatedAt)) next = upsertSession(next, s);
      }
      return next;
    }
    case "session":
      return upsertSession(state, action.session);
    case "thread": {
      const next = upsertSession(state, action.session);
      const live = next.threads[action.session.id]?.messages ?? [];
      // The fetched history is authoritative; messages that arrived by event since are appended.
      const messages = mergeMessages(action.messages, live);
      const draft = next.drafts[action.session.id];
      const drafts = draft && messages.some((m) => m.id === draft.messageId) ? without(next.drafts, action.session.id) : next.drafts;
      return { ...next, drafts, threads: { ...next.threads, [action.session.id]: { loaded: true, messages } } };
    }
    case "delta": {
      // Late deltas — after the final message, or after the turn was stopped — are dropped.
      if (state.abandoned[action.sessionId] === action.messageId) return state;
      if (state.threads[action.sessionId]?.messages.some((m) => m.id === action.messageId)) return state;
      const cur = state.drafts[action.sessionId];
      if (cur && cur.messageId === action.messageId && cur.text === action.text) return state;
      return { ...state, drafts: { ...state.drafts, [action.sessionId]: { messageId: action.messageId, text: action.text } } };
    }
    case "message": {
      const thread = state.threads[action.sessionId] ?? { loaded: false, messages: [] };
      const messages = mergeMessages(thread.messages, [action.message]);
      const draft = state.drafts[action.sessionId];
      const drafts = draft && (draft.messageId === action.message.id || action.message.role === "tutor") ? without(state.drafts, action.sessionId) : state.drafts;
      // Progress lines belong to the turn: the reply replaces them.
      const activity = action.message.role === "tutor" ? without(state.activity, action.sessionId) : state.activity;
      return { ...state, drafts, activity, threads: { ...state.threads, [action.sessionId]: { ...thread, messages } } };
    }
    case "activity": {
      const line = action.line.trim();
      if (!line) return state;
      const session = state.sessions.find((x) => x.id === action.sessionId);
      // A line that arrives after the turn ended has nothing to sit under.
      if (session && session.status !== "thinking") return state;
      const lines = [...(state.activity[action.sessionId] ?? []), line].slice(-ACTIVITY_LINES);
      return { ...state, activity: { ...state.activity, [action.sessionId]: lines } };
    }
    case "deleted":
      return {
        ...state,
        sessions: state.sessions.filter((s) => s.id !== action.id),
        threads: without(state.threads, action.id),
        drafts: without(state.drafts, action.id),
        changes: without(state.changes, action.id),
        abandoned: without(state.abandoned, action.id),
        activity: without(state.activity, action.id),
      };
  }
}

/**
 * Messages as shown: a user message resent after a failed or stopped turn appears once, not
 * twice in a row.
 */
export function visibleMessages(messages: readonly TutorMessage[]): TutorMessage[] {
  const out: TutorMessage[] = [];
  for (const m of messages) {
    const prev = out[out.length - 1];
    if (prev && prev.role === "user" && m.role === "user" && prev.text.trim() === m.text.trim()) out[out.length - 1] = m;
    else out.push(m);
  }
  return out;
}

export const BEGIN_TEXT = "Begin the session.";

/** What to send to get an unanswered turn going again: the last user message, or the opener. */
export function retryText(messages: readonly TutorMessage[]): string {
  const last = messages[messages.length - 1];
  return last && last.role === "user" ? last.text : BEGIN_TEXT;
}

/** True when the conversation is waiting on a reply that is not coming (failed or stopped turn). */
export function needsRetry(session: Pick<TutorSession, "status" | "completed"> & { kind?: TutorSession["kind"] }, messages: readonly TutorMessage[], loaded: boolean): boolean {
  if (session.status === "thinking") return false;
  if (session.status === "failed") return true;
  if (!loaded || session.completed) return false;
  const last = messages[messages.length - 1];
  // A tutor session opens with the tutor's message; a graph chat waits for the user's first one.
  if (!last) return sessionKind(session) === "tutor";
  return last.role === "user";
}

export const QUICK_ACTIONS = ["Show progress", "Harder", "Easier", "Just tell me"] as const;
