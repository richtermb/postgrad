import { useCallback, useEffect, useState } from "react";
import { NotePanel } from "./components/NotePanel";
import { Rail } from "./components/Rail";
import { ShakeIndicator } from "./components/ShakeIndicator";
import { Toasts } from "./components/Toasts";
import { Button, Spinner } from "./components/ui";
import { api } from "./lib/api";
import { useRoute, type Screen } from "./lib/router";
import { AppProvider, useApp } from "./lib/store";
import { useTheme, type ThemePref } from "./lib/theme";
import { teachNoteIds } from "./lib/tutor";
import { GraphScreen, type GraphChatState } from "./screens/GraphScreen";
import { InboxScreen } from "./screens/InboxScreen";
import { ReviewScreen } from "./screens/ReviewScreen";
import { SettingsScreen } from "./screens/SettingsScreen";
import { TutorScreen } from "./screens/TutorScreen";

const SCREEN_KEYS: Record<string, Screen> = { "1": "graph", "2": "review", "3": "tutor", "4": "inbox", "5": "settings" };
const NEXT_THEME: Record<ThemePref, ThemePref> = { system: "dark", dark: "light", light: "system" };

export default function App() {
  const { route, go } = useRoute();
  const openInbox = useCallback(() => go({ screen: "inbox", noteId: null }), [go]);
  return (
    <AppProvider onOpenInbox={openInbox}>
      <Shell route={route} go={go} />
    </AppProvider>
  );
}

function Shell({ route, go }: ReturnType<typeof useRoute>) {
  const app = useApp();
  const { pref, theme, setPref } = useTheme();
  const [trail, setTrail] = useState<string[]>([]);
  const [capturing, setCapturing] = useState(false);
  // Kept here so that the graph chat is still open, on the same conversation, after a visit to another screen.
  const [graphChat, setGraphChat] = useState<GraphChatState>({ open: false, id: null });
  const { screen, noteId } = route;
  const sessionId = route.sessionId ?? null;

  const navigate = useCallback(
    (s: Screen) => {
      setTrail([]);
      go({ screen: s, noteId: null });
    },
    [go],
  );

  const openNote = useCallback(
    (id: string) => {
      if (id === noteId) return;
      if (noteId) setTrail((t) => [...t.slice(-30), noteId]);
      go({ screen, noteId: id, sessionId });
    },
    [go, noteId, screen, sessionId],
  );

  const closeNote = useCallback(() => {
    setTrail([]);
    go({ screen, noteId: null, sessionId });
  }, [go, screen, sessionId]);

  const back = useCallback(() => {
    const prev = trail[trail.length - 1];
    if (!prev) return;
    setTrail((t) => t.slice(0, -1));
    go({ screen, noteId: prev, sessionId });
  }, [go, screen, sessionId, trail]);

  const openSession = useCallback(
    (id: string | null) => {
      setTrail([]);
      go({ screen: "tutor", noteId: null, sessionId: id });
    },
    [go],
  );

  const openCapture = useCallback(
    (id: string) => {
      setTrail([]);
      go({ screen: "inbox", noteId: null, captureId: id });
    },
    [go],
  );

  const openNoteInGraph = useCallback(
    (id: string) => {
      setTrail([]);
      go({ screen: "graph", noteId: id });
    },
    [go],
  );

  const { attempt, startTutor, graph } = app;
  const teach = useCallback(
    async (id: string) => {
      const session = await startTutor({ kind: "tutor", topic: null, noteIds: teachNoteIds(graph, id), targetLevel: null });
      if (session) openSession(session.id);
    },
    [startTutor, graph, openSession],
  );

  const capture = useCallback(async () => {
    setCapturing(true);
    await attempt("Could not capture", () => api.captureNow());
    setCapturing(false);
  }, [attempt]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if ((e.metaKey || e.ctrlKey) && !e.shiftKey && !e.altKey) {
        const s = SCREEN_KEYS[e.key];
        if (s) {
          e.preventDefault();
          navigate(s);
        }
        return;
      }
      if (e.key === "Escape" && noteId && !e.defaultPrevented) {
        const t = e.target;
        if (t instanceof HTMLElement && /^(INPUT|TEXTAREA|SELECT)$/.test(t.tagName)) return;
        closeNote();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [navigate, closeNote, noteId]);

  const pending = app.captures.filter((c) => c.status === "pending").length;
  const due = app.stats ? app.stats.dueNow + app.stats.newAvailable : 0;

  return (
    <div className="flex h-full min-w-0 text-fg">
      <Rail
        screen={screen}
        onNavigate={navigate}
        dueCount={due}
        pendingCount={pending}
        agentRunning={app.runs.some((r) => r.status === "running")}
        listening={app.status?.listening ?? false}
        shakeEnabled={app.settings?.shakeEnabled ?? true}
        themePref={pref}
        onCycleTheme={() => setPref(NEXT_THEME[pref])}
        onCapture={() => void capture()}
        capturing={capturing}
      />
      <main className="flex h-full min-w-0 flex-1">
        {!app.ready ? (
          <div className="flex flex-1 items-center justify-center gap-2 text-muted">
            <Spinner /> Opening your vault…
          </div>
        ) : app.loadError ? (
          <div className="flex flex-1 items-center justify-center p-8">
            <div className="max-w-md text-center">
              <p className="text-[15px] font-semibold">postgrad could not load your vault</p>
              <p className="mt-2 break-words text-muted">{app.loadError}</p>
              <Button className="mt-4" onClick={() => window.location.reload()}>
                Reload
              </Button>
            </div>
          </div>
        ) : (
          <>
            {screen === "graph" && <GraphScreen selectedId={noteId} theme={theme} onOpenNote={openNote} onCloseNote={closeNote} onCapture={() => void capture()} capturing={capturing} chat={graphChat} onChat={setGraphChat} />}
            {screen === "review" && <ReviewScreen onOpenNote={openNote} onGoToGraph={() => navigate("graph")} />}
            {screen === "tutor" && <TutorScreen sessionId={sessionId} onOpenSession={openSession} onOpenNote={openNote} />}
            {screen === "inbox" && <InboxScreen onCapture={() => void capture()} capturing={capturing} onOpenNote={openNoteInGraph} focusCaptureId={route.captureId ?? null} />}
            {screen === "settings" && <SettingsScreen onGoToInbox={() => navigate("inbox")} />}
            {noteId && <NotePanel noteId={noteId} onOpenNote={openNote} onClose={closeNote} canGoBack={trail.length > 0} onBack={back} onTeach={teach} onOpenCapture={openCapture} />}
          </>
        )}
      </main>
      <ShakeIndicator />
      <Toasts />
    </div>
  );
}
