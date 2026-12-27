import { useSyncExternalStore } from "react";

/**
 * Live agent log lines, kept outside React state so that a fast-streaming run re-renders
 * only the log view, not the whole app.
 */
const lines = new Map<string, string[]>();
const subs = new Set<() => void>();
const EMPTY: string[] = [];
const MAX_LINES = 2000;

function notify() {
  for (const fn of subs) fn();
}

export function appendLog(runId: string, line: string) {
  const prev = lines.get(runId) ?? EMPTY;
  const next = prev.length >= MAX_LINES ? [...prev.slice(prev.length - MAX_LINES + 1), line] : [...prev, line];
  lines.set(runId, next);
  notify();
}

export function setLog(runId: string, text: string) {
  lines.set(runId, text ? text.split("\n") : EMPTY);
  notify();
}

export function hasLog(runId: string): boolean {
  return lines.has(runId);
}

export function useRunLog(runId: string | null): string[] {
  return useSyncExternalStore(
    (cb) => {
      subs.add(cb);
      return () => subs.delete(cb);
    },
    () => (runId ? (lines.get(runId) ?? EMPTY) : EMPTY),
  );
}
