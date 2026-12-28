import type { GraphNode, NoteRef, TutorKind } from "./types";

/** Pure logic for the graph chat ("curator" sessions): which chats to list and which notes go along. */

export const CURATOR_TITLE = "Graph chat";
/** Keep this many `tutor:activity` lines under the thinking indicator. */
export const ACTIVITY_LINES = 4;

/** A session's kind; sessions saved before curator chats existed carry none and are tutor sessions. */
export function sessionKind(s: { kind?: TutorKind | null }): TutorKind {
  return s.kind === "curator" ? "curator" : "tutor";
}

export function sessionsOfKind<T extends { kind?: TutorKind | null }>(sessions: readonly T[], kind: TutorKind): T[] {
  return sessions.filter((s) => sessionKind(s) === kind);
}

/**
 * The notes sent as context with a curator message: the note open in the note panel first,
 * then the multi-selected nodes in the order they were picked. Notes that are no longer in the
 * graph are dropped, and so is an open note the user removed from the chip row.
 */
export function contextNotes(
  openId: string | null,
  selected: readonly string[],
  nodes: readonly Pick<GraphNode, "id" | "title">[],
  dismissedOpenId: string | null = null,
): NoteRef[] {
  const titles = new Map(nodes.map((n) => [n.id, n.title]));
  const out: NoteRef[] = [];
  const add = (id: string) => {
    const title = titles.get(id);
    if (title !== undefined && !out.some((r) => r.id === id)) out.push({ id, title });
  };
  if (openId && (openId !== dismissedOpenId || selected.includes(openId))) add(openId);
  for (const id of selected) add(id);
  return out;
}

/** Shift-click on a node: add it to the selection, or take it out. */
export function toggleSelected(selected: readonly string[], id: string): string[] {
  return selected.includes(id) ? selected.filter((x) => x !== id) : [...selected, id];
}

/** Selection after the graph changed: ids of notes that are gone are dropped. Returns the same array if nothing changed. */
export function pruneSelected(selected: readonly string[], nodes: readonly Pick<GraphNode, "id">[]): readonly string[] {
  const ids = new Set(nodes.map((n) => n.id));
  const next = selected.filter((id) => ids.has(id));
  return next.length === selected.length ? selected : next;
}

export type CuratorExample = { label: string; /** Put in the composer when the example is clicked. */ text: string };

function short(title: string): string {
  return title.length > 26 ? title.slice(0, 25).trimEnd() + "…" : title;
}

/**
 * Example requests for the empty state. They are written around the notes in context when
 * there are any, so that clicking one gives a request that is ready (or nearly ready) to send.
 */
export function curatorExamples(context: readonly NoteRef[]): CuratorExample[] {
  const [a, b] = context;
  const merge: CuratorExample =
    a && b
      ? { label: `Merge “${short(a.title)}” and “${short(b.title)}”`, text: `Merge [[${a.title}]] and [[${b.title}]] into one note.` }
      : a
        ? { label: "Merge this note with …", text: `Merge [[${a.title}]] with ` }
        : { label: "Merge the two notes about …", text: "Merge the two notes about " };
  const link: CuratorExample =
    a && b
      ? { label: "Add links between these notes", text: `Add links between [[${a.title}]] and [[${b.title}]].` }
      : a
        ? { label: "Add links between this note and …", text: `Add links between [[${a.title}]] and ` }
        : { label: "Add links between …", text: "Add links between " };
  return [
    merge,
    { label: "Find notes that overlap and suggest merges", text: "Find notes that overlap and suggest merges." },
    a ? { label: context.length > 1 ? "Delete these notes" : "Delete this note", text: `Delete ${context.map((n) => `[[${n.title}]]`).join(" and ")}.` } : { label: "Delete the note …", text: "Delete the note " },
    a ? { label: "Split this note into …", text: `Split [[${a.title}]] into one note per section.` } : { label: "Split … into smaller notes", text: "Split " },
    link,
    a ? { label: "Retitle this note …", text: `Retitle [[${a.title}]] to ` } : { label: "Retitle …", text: "Retitle " },
  ];
}
