import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { api } from "./api";
import { captureToastBody } from "./captures";
import { appendLog } from "./logs";
import { tutorDispatch } from "./tutorStore";
import type { AgentRun, Capture, Graph, NoticeAction, ReviewStats, Settings, Status, TutorSession, TutorStartArgs } from "./types";

export type Toast = {
  id: number;
  tone: "info" | "ok" | "error";
  title: string;
  body?: string;
  action?: { label: string; run: () => void };
  /** A one-click fix offered inside the toast. Such a toast stays until it is dismissed. */
  fix?: NoticeAction;
};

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
  /** Bumped whenever a tutor turn ends; views showing mastery refetch when it changes. */
  tutorVersion: number;
  /**
   * True once "Grant access" was clicked for Screen Recording. macOS applies the grant only
   * after a restart and the app cannot see it before, so the UI then asks for the restart.
   */
  screenRecordingRequested: boolean;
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
  /** Trigger the macOS Screen Recording prompt and open the right System Settings pane. */
  grantScreenRecording(): Promise<void>;
  restartApp(): Promise<void>;
  /** Start a session. A failure is a toast, or with `onError` is handed to the caller to show inline. */
  startTutor(args: TutorStartArgs, onError?: (message: string) => void): Promise<TutorSession | undefined>;
  /** Fetch a session's conversation (once; later messages arrive by events). */
  loadTutorThread(id: string): Promise<void>;
  /**
   * Send a message. `contextNoteIds` are the notes open or selected (graph chat only). With
   * `quiet`, a failure is returned as `error` for the caller to show inline instead of a toast.
   */
  sendTutor(id: string, text: string, contextNoteIds?: string[], quiet?: boolean): Promise<SendResult>;
  deleteTutor(id: string): Promise<boolean>;
};

export type SendResult = { ok: true } | { ok: false; error: string };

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
    tutorVersion: 0,
    screenRecordingRequested: false,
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
      // One toast per fix is enough: a repeat replaces the one already showing.
      setData((d) => ({ ...d, toasts: [...d.toasts.filter((x) => !t.fix || x.fix !== t.fix).slice(-3), { ...t, id }] }));
      if (!t.fix) window.setTimeout(() => dismissToast(id), t.tone === "error" ? 8000 : 5000);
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

  const grantScreenRecording = useCallback(async () => {
    try {
      await api.requestPermission("screenRecording");
      const status = await api.getStatus().catch(() => null);
      setData((d) => ({ ...d, status: status ?? d.status, screenRecordingRequested: true }));
    } catch (e) {
      toast({ tone: "error", title: "Could not request Screen Recording", body: errorMessage(e) });
    }
  }, [toast]);

  const restartApp = useCallback(async () => {
    await attempt("Could not restart postgrad", () => api.restartApp());
  }, [attempt]);

  const startTutor = useCallback(
    async (args: TutorStartArgs, onError?: (message: string) => void) => {
      try {
        const session = await api.tutorStart(args);
        tutorDispatch({ type: "thread", session, messages: [] });
        return session;
      } catch (e) {
        if (onError) onError(errorMessage(e));
        else toast({ tone: "error", title: "Could not start the session", body: errorMessage(e) });
        return undefined;
      }
    },
    [toast],
  );

  const loadTutorThread = useCallback(async (id: string) => {
    const { session, messages } = await api.tutorGetSession(id);
    tutorDispatch({ type: "thread", session, messages });
  }, []);

  const sendTutor = useCallback(
    async (id: string, text: string, contextNoteIds: string[] = [], quiet = false): Promise<SendResult> => {
      try {
        const message = await api.tutorSend(id, text, contextNoteIds);
        tutorDispatch({ type: "message", sessionId: id, message });
        return { ok: true };
      } catch (e) {
        const error = errorMessage(e);
        if (!quiet) toast({ tone: "error", title: "Could not send your message", body: error });
        return { ok: false, error };
      }
    },
    [toast],
  );

  const deleteTutor = useCallback(
    async (id: string) => {
      const ok = await attempt("Could not delete the session", () => api.tutorDeleteSession(id).then(() => true));
      if (!ok) return false;
      tutorDispatch({ type: "deleted", id });
      void api.getGraph().then((graph) => setData((d) => ({ ...d, graph, tutorVersion: d.tutorVersion + 1 }))).catch(() => undefined);
      return true;
    },
    [attempt],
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
        // The tutor is optional for the rest of the app: a failure here must not block the vault.
        const sessions = await api.tutorListSessions().catch(() => []);
        if (!cancelled) tutorDispatch({ type: "sessions", sessions });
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
        toast({ tone: "ok", title: "Captured", body: captureToastBody(c), action: { label: "Inbox", run: () => openInbox.current() } });
      }),
      api.on("capture:updated", (c) => setData((d) => ({ ...d, captures: upsert(d.captures, c) }))),
      api.on("capture:deleted", ({ id }) => setData((d) => ({ ...d, captures: d.captures.filter((c) => c.id !== id) }))),
      api.on("capture:notice", ({ kind, message, action }) =>
        toast({
          tone: kind === "ownWindow" || kind === "excludedApp" ? "info" : "error",
          title: kind === "noScreenRecording" || kind === "screenshotFailed" ? "Saved without a screenshot" : "Not captured",
          body: message,
          fix: action ?? undefined,
        }),
      ),
      api.on("tutor:session", (session) => {
        tutorDispatch({ type: "session", session });
        if (session.status === "thinking") return;
        // Levels may have moved, and with them the mastery shown on the graph and on notes.
        setData((d) => ({ ...d, tutorVersion: d.tutorVersion + 1 }));
        quiet(refreshGraph());
      }),
      api.on("tutor:delta", (d) => tutorDispatch({ type: "delta", ...d })),
      api.on("tutor:message", (m) => tutorDispatch({ type: "message", ...m })),
      api.on("tutor:activity", (a) => tutorDispatch({ type: "activity", ...a })),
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
        // A graph chat can merge or delete notes, which changes what a capture points at.
        quiet(refreshCaptures());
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
    () => ({ ...data, refreshGraph, refreshStats, refreshStatus, refreshCaptures, saveSettings, attempt, toast, dismissToast, grantScreenRecording, restartApp, startTutor, loadTutorThread, sendTutor, deleteTutor }),
    [data, refreshGraph, refreshStats, refreshStatus, refreshCaptures, saveSettings, attempt, toast, dismissToast, grantScreenRecording, restartApp, startTutor, loadTutorThread, sendTutor, deleteTutor],
  );
  return <Ctx.Provider value={value}>{children}</Ctx.Provider>;
}

export function useApp() {
  const v = useContext(Ctx);
  if (!v) throw new Error("useApp must be used inside <AppProvider>");
  return v;
}
