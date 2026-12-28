import { useCallback, useEffect, useState } from "react";

export type Screen = "graph" | "review" | "tutor" | "inbox" | "settings";
/**
 * `sessionId` applies to the Tutor screen only: a session id, "new" for the start form, or null
 * for the latest. `captureId` applies to the Inbox only: the capture to bring into view.
 */
export type Route = { screen: Screen; noteId: string | null; sessionId?: string | null; captureId?: string | null };

const SCREENS: Screen[] = ["graph", "review", "tutor", "inbox", "settings"];

export function parseHash(hash: string): Route {
  const raw = hash.replace(/^#\/?/, "");
  const [path = "", query = ""] = raw.split("?");
  const screen = (SCREENS as string[]).includes(path) ? (path as Screen) : "graph";
  const params = new URLSearchParams(query);
  const noteId = params.get("note");
  const sessionId = screen === "tutor" ? params.get("session") : null;
  const captureId = screen === "inbox" ? params.get("capture") : null;
  return { screen, noteId: noteId || null, sessionId: sessionId || null, captureId: captureId || null };
}

export function formatHash(r: Route): string {
  const parts: string[] = [];
  if (r.screen === "tutor" && r.sessionId) parts.push(`session=${encodeURIComponent(r.sessionId)}`);
  if (r.screen === "inbox" && r.captureId) parts.push(`capture=${encodeURIComponent(r.captureId)}`);
  if (r.noteId) parts.push(`note=${encodeURIComponent(r.noteId)}`);
  return `#/${r.screen}${parts.length ? `?${parts.join("&")}` : ""}`;
}

/** Hash-based routing: works identically in the Tauri webview and a browser, and gives Back for free. */
export function useRoute() {
  const [route, setRoute] = useState<Route>(() => parseHash(window.location.hash));

  useEffect(() => {
    const onHash = () => setRoute(parseHash(window.location.hash));
    window.addEventListener("hashchange", onHash);
    return () => window.removeEventListener("hashchange", onHash);
  }, []);

  const go = useCallback((next: Route, replace = false) => {
    const hash = formatHash(next);
    if (hash === window.location.hash) return;
    if (replace) {
      window.history.replaceState(null, "", hash);
      setRoute(next);
    } else window.location.hash = hash;
  }, []);

  return { route, go };
}
