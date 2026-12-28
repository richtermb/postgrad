import { fileName, hostOf, relativeTime } from "./format";
import type { Capture, GraphNode, NoteRef } from "./types";

/** Pure helpers for showing captures: titles, the meta line, and the notes they produced. */

/** The parts of a meta line that have something to say, trimmed, in order. */
export function metaParts(parts: readonly (string | null | undefined | false)[]): string[] {
  return parts.flatMap((p) => (typeof p === "string" && p.trim() ? [p.trim()] : []));
}

/** "a · b · c", skipping empty parts, so a missing value never leaves a dangling separator. */
export function joinMeta(parts: readonly (string | null | undefined | false)[], separator = " · "): string {
  return metaParts(parts).join(separator);
}

/** True when a capture has a real title: not empty, and not the backend's "Untitled capture" stand-in. */
export function hasTitle(c: Pick<Capture, "title">): boolean {
  const t = (c.title ?? "").trim();
  return t !== "" && t.toLowerCase() !== "untitled capture";
}

/**
 * What to show as a capture's title. The agent writes the title when it processes the capture;
 * until then (or if it never did) a muted placeholder stands in.
 */
export function captureTitle(c: Pick<Capture, "title" | "status">): { text: string; placeholder: boolean } {
  if (hasTitle(c)) return { text: c.title.trim(), placeholder: false };
  return { text: c.status === "pending" || c.status === "processing" ? "Waiting to be titled…" : "Untitled capture", placeholder: true };
}

/** The body of the "Captured" toast: the title if there is one, else where it came from. */
export function captureToastBody(c: Pick<Capture, "title" | "app" | "url">): string {
  if (hasTitle(c)) return c.title.trim();
  const from = joinMeta([c.app, hostOf(c.url)]);
  return from ? `From ${from}` : "Screenshot saved";
}

export type CaptureMetaPart = { kind: "app" | "host" | "document" | "time"; text: string; title?: string };

/** The line under a capture's title: app, then site or document, then when. Empty parts are left out. */
export function captureMeta(c: Pick<Capture, "app" | "url" | "documentPath" | "capturedAt">, now: number = Date.now()): CaptureMetaPart[] {
  const out: CaptureMetaPart[] = [];
  const app = (c.app ?? "").trim();
  if (app) out.push({ kind: "app", text: app });
  const host = hostOf(c.url);
  const doc = fileName(c.documentPath);
  if (host) out.push({ kind: "host", text: host, title: c.url ?? undefined });
  else if (doc) out.push({ kind: "document", text: doc, title: c.documentPath ?? undefined });
  const when = relativeTime(c.capturedAt, now);
  if (when) out.push({ kind: "time", text: when });
  return out;
}

/** The notes a capture produced that are still in the vault, with their current titles. */
export function captureNotes(c: Pick<Capture, "notes">, nodes: readonly Pick<GraphNode, "id" | "title">[]): NoteRef[] {
  const byId = new Map(nodes.map((n) => [n.id, n.title]));
  const seen = new Set<string>();
  const out: NoteRef[] = [];
  for (const id of c.notes ?? []) {
    const title = byId.get(id);
    if (title === undefined || seen.has(id)) continue;
    seen.add(id);
    out.push({ id, title });
  }
  return out;
}
