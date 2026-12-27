import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { api } from "./api";
import { appendLog } from "./logs";
import type { AgentRun, Capture, Graph, ReviewStats, Settings, Status } from "./types";

export type Toast = { id: number; tone: "info" | "ok" | "error"; title: string; body?: string; action?: { label: string; run: () => void } };

type AppData = {
  ready: boolean;
  loadError: string | null;
  status: Status | null;
  settings: Settings | null;
  stats: ReviewStats | null;
  graph: Graph | null;
  captures: Capture[];
  runs: AgentRun[];
  /** Bumped on every `vault:changed`; views holding vault data refetch when it changes. */
  vaultVersion: number;
  toasts: Toast[];
};

type AppActions = {
  refreshGraph(): Promise<void>;
  refreshStats(): Promise<void>;
  refreshStatus(): Promise<void>;
  refreshCaptures(): Promise<void>;
  saveSettings(patch: Partial<Settings>): Promise<void>;
  /** Run a backend action; failures surface as an error toast instead of an unhandled rejection. */
  attempt<T>(label: string, fn: () => Promise<T>): Promise<T | undefined>;
  toast(t: Omit<Toast, "id">): void;
  dismissToast(id: number): void;
};

const Ctx = createContext<(AppData & AppActions) | null>(null);

export function errorMessage(e: unknown): string {
  if (e instanceof Error) return e.message;
  if (typeof e === "string") return e;
  try {
    return JSON.stringify(e);
  } catch {
    return String(e);
  }
}

function upsert<T extends { id: string }>(list: T[], item: T, prepend = true): T[] {
  const i = list.findIndex((x) => x.id === item.id);
  if (i === -1) return prepend ? [item, ...list] : [...list, item];
  const next = list.slice();
  next[i] = item;
  return next;
}

export function AppProvider({ children, onOpenInbox }: { children: ReactNode; onOpenInbox: () => void }) {
  const [data, setData] = useState<AppData>({
    ready: false,
    loadError: null,
    status: null,
    settings: null,
    stats: null,
    graph: null,
    captures: [],
    runs: [],
    vaultVersion: 0,
    toasts: [],
  });
  const toastSeq = useRef(0);
  const openInbox = useRef(onOpenInbox);
  openInbox.current = onOpenInbox;
  const settingsRef = useRef<Settings | null>(null);
  settingsRef.current = data.settings;

  const dismissToast = useCallback((id: number) => {
    setData((d) => ({ ...d, toasts: d.toasts.filter((t) => t.id !== id) }));
  }, []);

  const toast = useCallback(
    (t: Omit<Toast, "id">) => {
      const id = ++toastSeq.current;
      setData((d) => ({ ...d, toasts: [...d.toasts.slice(-3), { ...t, id }] }));
      window.setTimeout(() => dismissToast(id), t.tone === "error" ? 8000 : 5000);
    },
    [dismissToast],
  );

  const refreshGraph = useCallback(async () => {
    const graph = await api.getGraph();
    setData((d) => ({ ...d, graph }));
  }, []);
  const refreshStats = useCallback(async () => {
    const stats = await api.getReviewStats();
    setData((d) => ({ ...d, stats }));
  }, []);
  const refreshStatus = useCallback(async () => {
    const status = await api.getStatus();
    setData((d) => ({ ...d, status }));
  }, []);
  const refreshCaptures = useCallback(async () => {
    const captures = await api.listCaptures();
    setData((d) => ({ ...d, captures }));
  }, []);

  const attempt = useCallback(
    async <T,>(label: string, fn: () => Promise<T>): Promise<T | undefined> => {
      try {
        return await fn();
      } catch (e) {
        toast({ tone: "error", title: label, body: errorMessage(e) });
        return undefined;
      }
    },
    [toast],
  );

  const saveSettings = useCallback(
    async (patch: Partial<Settings>) => {
      const current = settingsRef.current;
      if (!current) return;
      const optimistic = { ...current, ...patch };
      settingsRef.current = optimistic;
      setData((d) => ({ ...d, settings: optimistic }));
      try {
        const saved = await api.setSettings(optimistic);
        // Only adopt the server copy if no newer edit happened meanwhile.
        if (settingsRef.current === optimistic) setData((d) => ({ ...d, settings: saved }));
        const [status, stats] = await Promise.all([api.getStatus(), api.getReviewStats()]);
        setData((d) => ({ ...d, status, stats }));
      } catch (e) {
        setData((d) => ({ ...d, settings: current }));
        toast({ tone: "error", title: "Could not save settings", body: errorMessage(e) });
      }
    },
    [toast],
  );

  // Initial load.
  useEffect(() => {
    let cancelled = false;
    (async () => {
      try {
        const [status, settings, stats, graph, captures, runs] = await Promise.all([
          api.getStatus(),
          api.getSettings(),
          api.getReviewStats(),
          api.getGraph(),
          api.listCaptures(),
          api.listAgentRuns(),
        ]);
        if (!cancelled) setData((d) => ({ ...d, ready: true, status, settings, stats, graph, captures, runs }));
      } catch (e) {
        if (!cancelled) setData((d) => ({ ...d, ready: true, loadError: errorMessage(e) }));
      }
    })();
    return () => {
      cancelled = true;
    };
  }, []);

  // Backend events.
  useEffect(() => {
    const quiet = (p: Promise<unknown>) => void p.catch(() => undefined);
    const offs = [
      api.on("capture:created", (c) => {
        setData((d) => ({ ...d, captures: upsert(d.captures, c) }));
        toast({ tone: "ok", title: "Captured", body: c.title, action: { label: "Inbox", run: () => openInbox.current() } });
      }),
      api.on("capture:updated", (c) => setData((d) => ({ ...d, captures: upsert(d.captures, c) }))),
      api.on("capture:deleted", ({ id }) => setData((d) => ({ ...d, captures: d.captures.filter((c) => c.id !== id) }))),
      api.on("capture:notice", ({ kind, message }) =>
        toast({
          tone: kind === "ownWindow" || kind === "excludedApp" ? "info" : "error",
          title: kind === "noScreenRecording" || kind === "screenshotFailed" ? "Saved without a screenshot" : "Not captured",
          body: message,
        }),
      ),
      api.on("settings:changed", (settings) => setData((d) => ({ ...d, settings }))),
      api.on("agent:run", (run) => {
        setData((d) => ({ ...d, runs: upsert(d.runs, run) }));
        if (run.status === "running") return;
        quiet(refreshCaptures());
        const what = run.kind === "ingest" ? "Inbox processed" : "Vault reorganized";
        if (run.status === "succeeded") toast({ tone: "ok", title: what, body: run.summary ?? undefined });
        else if (run.status === "failed")
          toast({ tone: "error", title: run.kind === "ingest" ? "Processing failed" : "Reorganize failed", body: run.error ?? undefined, action: { label: "Details", run: () => openInbox.current() } });
        else toast({ tone: "info", title: "Agent run cancelled" });
      }),
      api.on("agent:log", ({ runId, line }) => appendLog(runId, line)),
      api.on("vault:changed", () => {
        setData((d) => ({ ...d, vaultVersion: d.vaultVersion + 1 }));
        quiet(refreshGraph());
        quiet(refreshStats());
      }),
    ];
    return () => offs.forEach((off) => off());
  }, [toast, refreshCaptures, refreshGraph, refreshStats]);

  // Permissions and agent detection can change while the window is in the background.
  useEffect(() => {
    const onFocus = () => void refreshStatus().catch(() => undefined);
    window.addEventListener("focus", onFocus);
    return () => window.removeEventListener("focus", onFocus);
  }, [refreshStatus]);

  // Cards become due as time passes; keep the badge honest.
  useEffect(() => {
    const id = window.setInterval(() => void refreshStats().catch(() => undefined), 60_000);
    return () => window.clearInterval(id);
  }, [refreshStats]);

  const value = useMemo(
    () => ({ ...data, refreshGraph, refreshStats, refreshStatus, refreshCaptures, saveSettings, attempt, toast, dismissToast }),
    [data, refreshGraph, refreshStats, refreshStatus, refreshCaptures, saveSettings, attempt, toast, dismissToast],
  );
  return <Ctx.Provider value={value}>{children}</Ctx.Provider>;
}

export function useApp() {
  const v = useContext(Ctx);
  if (!v) throw new Error("useApp must be used inside <AppProvider>");
  return v;
}
