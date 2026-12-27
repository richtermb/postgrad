import { useCallback, useEffect, useState } from "react";

export type Screen = "graph" | "review" | "inbox" | "settings";
export type Route = { screen: Screen; noteId: string | null };

const SCREENS: Screen[] = ["graph", "review", "inbox", "settings"];

export function parseHash(hash: string): Route {
  const raw = hash.replace(/^#\/?/, "");
  const [path = "", query = ""] = raw.split("?");
  const screen = (SCREENS as string[]).includes(path) ? (path as Screen) : "graph";
  const noteId = new URLSearchParams(query).get("note");
  return { screen, noteId: noteId || null };
}

export function formatHash(r: Route): string {
  return `#/${r.screen}${r.noteId ? `?note=${encodeURIComponent(r.noteId)}` : ""}`;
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
