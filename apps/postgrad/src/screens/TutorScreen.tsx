import { ArrowDown, ArrowUp, Check, MessagesSquare, PanelRight, Plus, RotateCcw, Search, Square, Trash2, X } from "lucide-react";
import { memo, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type RefObject } from "react";
import { Markdown } from "../components/Markdown";
import { NoAgentNotice } from "../components/NoAgentNotice";
import { KindIcon } from "../components/NotePanel";
import { SkillMap } from "../components/SkillMap";
import { Button, IconButton, Pill, Segmented, Spinner, cx } from "../components/ui";
import { api } from "../lib/api";
import { relativeTime } from "../lib/format";
import { tagCounts } from "../lib/graph";
import { errorMessage, useApp } from "../lib/store";
import { BEGIN_TEXT, DEFAULT_TARGET, needsRetry, notesWithTag, QUICK_ACTIONS, retryText, teachNoteIds, visibleMessages } from "../lib/tutor";
import { useTutor } from "../lib/tutorStore";
import type { NoteRef, SearchHit, TutorMessage, TutorSession } from "../lib/types";
import { agentName } from "./InboxScreen";

type Props = {
  /** A session id, "new" for the start form, or null for the most recent session. */
  sessionId: string | null;
  onOpenSession: (id: string | null) => void;
  onOpenNote: (id: string) => void;
};

/** Below this width of the screen (≈1100px window) the skill map becomes a drawer. */
const MAP_MIN_WIDTH = 1030;
const LIST_MIN_WIDTH = 600;

function useWidth(ref: RefObject<HTMLElement | null>): number | null {
  const [width, setWidth] = useState<number | null>(null);
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    setWidth(el.clientWidth);
    const ro = new ResizeObserver(() => setWidth(el.clientWidth));
    ro.observe(el);
    return () => ro.disconnect();
  }, [ref]);
  return width;
}

export function TutorScreen({ sessionId, onOpenSession, onOpenNote }: Props) {
  const { status, ready } = useApp();
  const sessions = useTutor((s) => s.sessions);
  const listed = useTutor((s) => s.listed);
  const root = useRef<HTMLDivElement>(null);
  const width = useWidth(root);
  const [mapOpen, setMapOpen] = useState(false);

  const noAgent = status !== null && status.activeAgent === null;
  const composing = sessionId === "new" || (sessionId === null && listed && sessions.length === 0);
  const currentId = composing ? null : (sessionId ?? sessions[0]?.id ?? null);
  const current = sessions.find((s) => s.id === currentId) ?? null;
  const wide = width === null || width >= MAP_MIN_WIDTH;
  const showList = width === null || width >= LIST_MIN_WIDTH;

  return (
    <div ref={root} className="flex h-full min-w-0 flex-1 flex-col bg-bg" data-testid="tutor-screen">
      <header className="flex h-11 shrink-0 items-center gap-3 border-b border-line px-5">
        <h1 className="text-[13px] font-semibold">Tutor</h1>
        <span className="truncate text-[12px] text-muted">One question at a time, until you can do it without help</span>
        {status?.activeAgent && (
          <span className="ml-auto shrink-0 text-[11.5px] text-faint" title={status.agents[status.activeAgent] ?? undefined}>
            using {agentName(status.activeAgent)}
          </span>
        )}
      </header>
      {noAgent && <NoAgentNotice testid="tutor-no-agent" purpose="The tutor is a conversation with a coding agent installed on this Mac. Earlier sessions stay readable, but a new question needs one." />}

      <div className="relative flex min-h-0 flex-1">
        {showList && (
          <aside className={cx("flex shrink-0 flex-col border-r border-line bg-surface", wide ? "w-[236px]" : "w-[204px]")} aria-label="Tutor sessions">
            <div className="shrink-0 p-2.5">
              <Button className="w-full" icon={<Plus className="h-3.5 w-3.5" />} onClick={() => onOpenSession("new")} aria-pressed={composing} data-testid="new-session">
                New session
              </Button>
            </div>
            {sessions.length === 0 ? (
              <p className="px-4 py-2 leading-relaxed text-muted">{ready && listed ? "No sessions yet." : ""}</p>
            ) : (
              <ul className="min-h-0 flex-1 overflow-y-auto pb-2" data-testid="session-list">
                {sessions.map((s) => (
                  <SessionRow key={s.id} session={s} active={s.id === currentId} onClick={() => onOpenSession(s.id)} />
                ))}
              </ul>
            )}
          </aside>
        )}

        {composing ? (
          <NewSession noAgent={noAgent} onStarted={(id) => onOpenSession(id)} onCancel={sessions.length > 0 ? () => onOpenSession(null) : null} />
        ) : currentId ? (
          <Conversation
            key={currentId}
            id={currentId}
            session={current}
            noAgent={noAgent}
            onOpenNote={onOpenNote}
            onGone={() => onOpenSession(null)}
            mapToggle={wide ? null : { open: mapOpen, toggle: () => setMapOpen((o) => !o) }}
          />
        ) : null}

        {current && !composing && wide && (
          <aside className="flex w-[304px] shrink-0 flex-col border-l border-line bg-surface" aria-label="Skill map">
            <SkillMapFor session={current} onOpenNote={onOpenNote} />
          </aside>
        )}
        {current && !composing && !wide && mapOpen && (
          <aside className="animate-fade absolute inset-y-0 right-0 z-20 flex w-[min(304px,100%)] flex-col border-l border-line-strong bg-surface shadow-pop" aria-label="Skill map" data-testid="skill-map-drawer">
            <div className="flex h-9 shrink-0 items-center justify-end border-b border-line px-1.5">
              <IconButton label="Close skill map" onClick={() => setMapOpen(false)}>
                <X className="h-4 w-4" />
              </IconButton>
            </div>
            <SkillMapFor session={current} onOpenNote={onOpenNote} />
          </aside>
        )}
      </div>
    </div>
  );
}

function SkillMapFor({ session, onOpenNote }: { session: TutorSession; onOpenNote: (id: string) => void }) {
  const changes = useTutor((s) => s.changes[session.id]);
  const seq = useTutor((s) => s.seq);
  return <SkillMap session={session} changes={changes} seq={seq} onOpenNote={onOpenNote} />;
}

function SessionRow({ session: s, active, onClick }: { session: TutorSession; active: boolean; onClick: () => void }) {
  const pct = Math.round(Math.min(1, Math.max(0, s.overall)) * 100);
  return (
    <li>
      <button
        type="button"
        onClick={onClick}
        aria-current={active}
        data-session={s.id}
        data-status={s.status}
        data-completed={s.completed}
        className={cx("flex w-full flex-col gap-1.5 px-3.5 py-2 text-left transition-colors hover:bg-hover", active && "bg-raised")}
      >
        <span className="flex w-full items-center gap-1.5">
          <span className="min-w-0 flex-1 truncate text-[13px] font-medium text-fg" title={s.title}>
            {s.title}
          </span>
          {s.status === "thinking" ? (
            <Spinner className="h-3 w-3 shrink-0 text-accent" />
          ) : s.status === "failed" ? (
            <span className="h-2 w-2 shrink-0 rounded-full bg-danger" role="img" aria-label="The last turn failed" title="The last turn failed" />
          ) : null}
        </span>
        <span className="flex w-full items-center gap-2">
          <span className="h-1 min-w-0 flex-1 overflow-hidden rounded-full bg-line" role="progressbar" aria-label="Progress" aria-valuemin={0} aria-valuemax={100} aria-valuenow={pct}>
            <span className={cx("block h-full rounded-full", s.completed ? "bg-ok" : "bg-accent")} style={{ width: `${pct}%` }} />
          </span>
          <span className="w-8 shrink-0 text-right text-[11.5px] text-muted tabular-nums">{pct}%</span>
        </span>
        <span className="flex w-full items-center gap-1.5 text-[11.5px] text-faint">
          {s.completed && (
            <span className="inline-flex items-center gap-1 font-medium text-ok" data-testid="session-mastered">
              <Check className="h-3 w-3" strokeWidth={2.5} /> Mastered
            </span>
          )}
          {s.completed && <span>·</span>}
          <span>{relativeTime(s.updatedAt)}</span>
        </span>
      </button>
    </li>
  );
}

// ── New session ──────────────────────────────────────────────────────────────────────────

function NewSession({ noAgent, onStarted, onCancel }: { noAgent: boolean; onStarted: (id: string) => void; onCancel: (() => void) | null }) {
  const { graph, status, startTutor } = useApp();
  const [topic, setTopic] = useState("");
  const [picked, setPicked] = useState<string[]>([]);
  const [target, setTarget] = useState<"4" | "5">(String(DEFAULT_TARGET) as "4");
  const [starting, setStarting] = useState(false);

  const titles = useMemo(() => new Map((graph?.nodes ?? []).map((n) => [n.id, n])), [graph]);
  const tags = useMemo(() => tagCounts((graph?.nodes ?? []).filter((n) => n.kind === "concept")).slice(0, 6), [graph]);
  const hubs = useMemo(
    () =>
      [...(graph?.nodes ?? [])]
        .filter((n) => n.kind === "concept" && n.degree >= 3)
        .sort((a, b) => b.degree - a.degree || a.title.localeCompare(b.title))
        .slice(0, 5),
    [graph],
  );

  const add = useCallback((ids: string[]) => setPicked((p) => [...p, ...ids.filter((id) => !p.includes(id))]), []);
  const canStart = !noAgent && !starting && (topic.trim() !== "" || picked.length > 0);

  const start = async () => {
    if (!canStart) return;
    setStarting(true);
    const session = await startTutor({ topic: topic.trim() || null, noteIds: picked, targetLevel: Number(target) });
    setStarting(false);
    if (session) onStarted(session.id);
  };

  return (
    <section className="min-h-0 min-w-0 flex-1 overflow-y-auto" aria-label="New session" data-testid="tutor-new">
      <form
        className="mx-auto flex w-full max-w-[600px] flex-col gap-5 px-6 py-8"
        onSubmit={(e) => {
          e.preventDefault();
          void start();
        }}
      >
        <div>
          <h2 className="text-[20px] font-semibold tracking-[-0.01em]">What do you want to learn?</h2>
          <p className="mt-1.5 text-[13.5px] leading-relaxed text-muted">
            {status?.activeAgent ? agentName(status.activeAgent) : "Your agent"} becomes a Socratic tutor: it splits the topic into subskills, checks where you stand, then asks one question at a time — no lectures — until you reach the target
            on every one.
          </p>
        </div>

        <label className="flex flex-col gap-1.5">
          <span className="text-[12.5px] font-medium text-fg">Topic</span>
          <input
            value={topic}
            onChange={(e) => setTopic(e.target.value)}
            placeholder={picked.length ? "Optional — a name or angle for this session" : "e.g. Why the Roman Republic fell"}
            data-testid="tutor-topic"
            className="no-ring h-8 rounded-md border border-line-strong bg-surface px-2.5 text-[13px] outline-none placeholder:text-faint focus:border-accent"
          />
        </label>

        <div className="flex flex-col gap-2">
          <div className="flex items-baseline justify-between">
            <span className="text-[12.5px] font-medium text-fg">
              Notes to study{picked.length > 0 && <span className="ml-1.5 font-normal text-muted tabular-nums">{picked.length}</span>}
            </span>
            {picked.length > 0 && (
              <button type="button" className="text-[12px] text-muted hover:text-fg hover:underline" onClick={() => setPicked([])}>
                Clear
              </button>
            )}
          </div>
          <NoteSearch picked={picked} onAdd={(id) => add([id])} onAddLinked={(id) => add(teachNoteIds(graph, id))} />
          {picked.length > 0 && (
            <ul className="flex max-h-[7.5rem] flex-wrap gap-1.5 overflow-y-auto" data-testid="tutor-picked">
              {picked.map((id) => (
                <li key={id} className="inline-flex h-6 max-w-full items-center gap-1 rounded-md border border-line bg-raised pr-0.5 pl-2 text-[12px] text-fg" data-picked={id}>
                  <span className="truncate">{titles.get(id)?.title ?? id}</span>
                  <button type="button" aria-label={`Remove ${titles.get(id)?.title ?? id}`} className="rounded p-0.5 text-faint hover:bg-hover hover:text-fg" onClick={() => setPicked((p) => p.filter((x) => x !== id))}>
                    <X className="h-3 w-3" />
                  </button>
                </li>
              ))}
            </ul>
          )}
          {(tags.length > 0 || hubs.length > 0) && (
            <div className="mt-1 flex flex-col gap-2 rounded-lg border border-line bg-surface p-3">
              {tags.length > 0 && (
                <div className="flex flex-wrap items-center gap-1.5">
                  <span className="w-full text-[12px] text-muted">Everything tagged</span>
                  {tags.map((t) => (
                    <QuickPick key={t.tag} pick={`tag:${t.tag}`} onClick={() => add(notesWithTag(graph, t.tag))}>
                      #{t.tag} <span className="text-faint tabular-nums">{t.count}</span>
                    </QuickPick>
                  ))}
                </div>
              )}
              {hubs.length > 0 && (
                <div className="flex flex-wrap items-center gap-1.5">
                  <span className="w-full text-[12px] text-muted">A concept and the concepts it links to</span>
                  {hubs.map((n) => (
                    <QuickPick key={n.id} pick={`hub:${n.id}`} onClick={() => add(teachNoteIds(graph, n.id))}>
                      {n.title} <span className="text-faint tabular-nums">+{teachNoteIds(graph, n.id).length - 1}</span>
                    </QuickPick>
                  ))}
                </div>
              )}
            </div>
          )}
          {graph !== null && graph.nodes.length === 0 && <p className="text-[12.5px] text-muted">Your vault has no notes yet. You can still study a topic — the tutor works from what it knows.</p>}
        </div>

        <div className="flex items-center gap-4">
          <div className="min-w-0 flex-1">
            <div className="text-[12.5px] font-medium text-fg">Stop when every subskill reaches</div>
            <div className="mt-0.5 text-[12.5px] text-muted">{target === "4" ? "Level 4: you can do it independently." : "Level 5: you can teach it and handle the edge cases. Takes longer."}</div>
          </div>
          <Segmented<"4" | "5">
            label="Target level"
            value={target}
            onChange={setTarget}
            options={[
              { value: "4", label: "Independent · 4" },
              { value: "5", label: "Full mastery · 5" },
            ]}
          />
        </div>

        <div className="flex items-center gap-2">
          <Button
            variant="primary"
            type="submit"
            disabled={!canStart}
            icon={starting ? <Spinner /> : <MessagesSquare className="h-3.5 w-3.5" />}
            title={noAgent ? "No agent CLI found" : !canStart && !starting ? "Enter a topic or choose at least one note" : undefined}
            data-testid="tutor-start"
          >
            Start session
          </Button>
          {onCancel && (
            <Button variant="ghost" onClick={onCancel}>
              Cancel
            </Button>
          )}
        </div>
      </form>
    </section>
  );
}

function QuickPick({ children, onClick, pick }: { children: React.ReactNode; onClick: () => void; pick: string }) {
  return (
    <button
      type="button"
      onClick={onClick}
      data-pick={pick}
      className="inline-flex h-6 max-w-full items-center gap-1.5 rounded-full border border-line-strong px-2.5 text-[12px] text-fg transition-colors hover:border-accent hover:bg-accent-soft"
    >
      {children}
    </button>
  );
}

function NoteSearch({ picked, onAdd, onAddLinked }: { picked: string[]; onAdd: (id: string) => void; onAddLinked: (id: string) => void }) {
  const [query, setQuery] = useState("");
  const [hits, setHits] = useState<SearchHit[] | null>(null);
  const [open, setOpen] = useState(false);

  useEffect(() => {
    const q = query.trim();
    if (!q) {
      setHits(null);
      return;
    }
    let cancelled = false;
    const t = window.setTimeout(() => {
      api
        .searchNotes(q)
        .then((h) => !cancelled && setHits(h))
        .catch(() => !cancelled && setHits([]));
    }, 120);
    return () => {
      cancelled = true;
      window.clearTimeout(t);
    };
  }, [query]);

  return (
    <div className="relative" onBlur={(e) => !e.currentTarget.contains(e.relatedTarget) && setOpen(false)}>
      <div className="flex h-8 items-center gap-2 rounded-md border border-line-strong bg-surface px-2.5 focus-within:border-accent">
        <Search className="h-3.5 w-3.5 shrink-0 text-faint" aria-hidden="true" />
        <input
          value={query}
          onChange={(e) => {
            setQuery(e.target.value);
            setOpen(true);
          }}
          onFocus={() => setOpen(true)}
          onKeyDown={(e) => {
            if (e.key === "Escape") {
              e.stopPropagation();
              setQuery("");
            } else if (e.key === "Enter") {
              e.preventDefault(); // choosing a note must not submit the form
              const first = hits?.find((h) => !picked.includes(h.id));
              if (first) onAdd(first.id);
            }
          }}
          placeholder="Search your notes to add them"
          aria-label="Search notes to study"
          data-testid="tutor-note-search"
          className="no-ring min-w-0 flex-1 bg-transparent text-[13px] outline-none placeholder:text-faint"
        />
      </div>
      {open && hits !== null && (
        <ul className="absolute inset-x-0 top-9 z-20 max-h-[min(300px,45vh)] overflow-y-auto rounded-lg border border-line-strong bg-surface p-1 shadow-pop" data-testid="tutor-note-hits">
          {hits.length === 0 ? (
            <li className="px-2.5 py-2 text-muted">No notes found</li>
          ) : (
            hits.map((h) => {
              const have = picked.includes(h.id);
              return (
                <li key={h.id} className="flex items-center gap-1 rounded-md hover:bg-hover">
                  <button type="button" disabled={have} onClick={() => onAdd(h.id)} data-add={h.id} className="flex min-w-0 flex-1 items-center gap-1.5 px-2.5 py-1.5 text-left disabled:opacity-50">
                    <KindIcon kind={h.kind} className="h-3 w-3" />
                    <span className="truncate font-medium text-fg">{h.title}</span>
                    {have && <Check className="h-3 w-3 shrink-0 text-ok" strokeWidth={2.5} />}
                  </button>
                  <button type="button" onClick={() => onAddLinked(h.id)} data-add-linked={h.id} className="mr-1 shrink-0 rounded px-1.5 py-0.5 text-[11.5px] text-muted hover:bg-raised hover:text-fg" title="Add this note and the concepts it is linked with">
                    + linked
                  </button>
                </li>
              );
            })
          )}
        </ul>
      )}
    </div>
  );
}

// ── Conversation ─────────────────────────────────────────────────────────────────────────

const EMPTY: TutorMessage[] = [];

function Conversation({
  id,
  session,
  noAgent,
  onOpenNote,
  onGone,
  mapToggle,
}: {
  id: string;
  session: TutorSession | null;
  noAgent: boolean;
  onOpenNote: (id: string) => void;
  onGone: () => void;
  mapToggle: { open: boolean; toggle: () => void } | null;
}) {
  const { graph, loadTutorThread, sendTutor, deleteTutor, attempt } = useApp();
  const thread = useTutor((s) => s.threads[id]);
  const draft = useTutor((s) => s.drafts[id]);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [text, setText] = useState("");
  const [sending, setSending] = useState(false);
  const [confirmDelete, setConfirmDelete] = useState(false);
  const [atBottom, setAtBottom] = useState(true);
  const scroller = useRef<HTMLDivElement>(null);
  const input = useRef<HTMLTextAreaElement>(null);
  const stick = useRef(true);

  const loaded = thread?.loaded ?? false;
  const messages = useMemo(() => visibleMessages(thread?.messages ?? EMPTY), [thread]);
  const links: NoteRef[] = useMemo(() => (graph?.nodes ?? []).map((n) => ({ id: n.id, title: n.title })), [graph]);
  const thinking = session?.status === "thinking";
  const streaming = thinking && draft ? draft.text : null;

  useEffect(() => {
    if (loaded) return;
    let cancelled = false;
    setLoadError(null);
    loadTutorThread(id).catch((e) => !cancelled && setLoadError(errorMessage(e)));
    return () => {
      cancelled = true;
    };
  }, [id, loaded, loadTutorThread]);

  // Follow the newest text unless the reader has scrolled up to re-read something.
  useLayoutEffect(() => {
    const el = scroller.current;
    if (el && stick.current) el.scrollTop = el.scrollHeight;
  }, [messages, streaming, thinking, loaded, session?.status, session?.completed]);

  const toBottom = useCallback(() => {
    stick.current = true;
    setAtBottom(true);
    const el = scroller.current;
    if (el) el.scrollTop = el.scrollHeight;
  }, []);

  // Grow the composer with its content, up to a few lines.
  useLayoutEffect(() => {
    const el = input.current;
    if (!el) return;
    el.style.height = "auto";
    el.style.height = `${Math.min(el.scrollHeight, 132)}px`;
  }, [text]);

  // Give the keyboard back to the composer when the tutor has finished.
  const wasThinking = useRef(false);
  useEffect(() => {
    if (wasThinking.current && !thinking) input.current?.focus();
    wasThinking.current = thinking;
  }, [thinking]);

  const send = useCallback(
    async (body: string) => {
      const t = body.trim();
      if (!t || thinking || sending || noAgent) return false;
      setSending(true);
      toBottom();
      const ok = await sendTutor(id, t);
      setSending(false);
      return ok;
    },
    [id, thinking, sending, noAgent, sendTutor, toBottom],
  );

  const submit = async () => {
    const body = text;
    if (!body.trim()) return;
    setText("");
    if (!(await send(body))) setText(body);
  };

  const stop = () => void attempt("Could not stop the tutor", () => api.tutorCancel(id));

  const remove = async () => {
    if (!confirmDelete) {
      setConfirmDelete(true);
      window.setTimeout(() => setConfirmDelete(false), 3500);
      return;
    }
    if (await deleteTutor(id)) onGone();
  };

  if (!session) {
    return (
      <section className="flex min-w-0 flex-1 items-center justify-center p-8" data-testid="tutor-missing">
        {loadError ? (
          <div className="max-w-sm text-center">
            <p className="font-medium text-fg">This session could not be opened.</p>
            <p className="mt-1 break-words text-muted">{loadError}</p>
            <Button className="mt-3" onClick={onGone}>
              Go to the latest session
            </Button>
          </div>
        ) : (
          <span className="flex items-center gap-2 text-muted">
            <Spinner /> Opening the session…
          </span>
        )}
      </section>
    );
  }

  const busy = thinking || sending;
  const retry = needsRetry(session, thread?.messages ?? EMPTY, loaded);
  const retryWith = retryText(thread?.messages ?? EMPTY);
  const pct = Math.round(session.overall * 100);

  return (
    <section className="relative flex min-h-0 min-w-0 flex-1 flex-col" aria-label="Conversation" data-testid="tutor-conversation" data-session-id={session.id} data-status={session.status} data-completed={session.completed}>
      <div className="flex h-10 shrink-0 items-center gap-2 border-b border-line px-5">
        <h2 className="min-w-0 truncate text-[13.5px] font-semibold" title={session.topic} data-testid="tutor-title">
          {session.title}
        </h2>
        {session.completed && (
          <Pill tone="ok">
            <Check className="h-3 w-3" strokeWidth={2.5} /> Mastered
          </Pill>
        )}
        <span className="hidden shrink-0 text-[11.5px] text-faint sm:inline">{agentName(session.agent)}</span>
        <div className="ml-auto flex shrink-0 items-center gap-1">
          {mapToggle && (
            <Button size="sm" variant={mapToggle.open ? "default" : "ghost"} icon={<PanelRight className="h-3.5 w-3.5" />} onClick={mapToggle.toggle} aria-pressed={mapToggle.open} data-testid="skill-map-toggle">
              Skill map <span className="tabular-nums">{pct}%</span>
            </Button>
          )}
          {confirmDelete ? (
            <Button size="sm" variant="danger" onClick={() => void remove()} data-testid="tutor-delete-confirm">
              Delete session?
            </Button>
          ) : (
            <IconButton label="Delete session" onClick={() => void remove()} disabled={thinking} data-testid="tutor-delete">
              <Trash2 className="h-3.5 w-3.5" />
            </IconButton>
          )}
        </div>
      </div>

      <div
        ref={scroller}
        onScroll={(e) => {
          const el = e.currentTarget;
          const near = el.scrollHeight - el.scrollTop - el.clientHeight < 48;
          stick.current = near;
          if (near !== atBottom) setAtBottom(near);
        }}
        className="min-h-0 flex-1 overflow-y-auto"
        data-testid="tutor-scroll"
      >
        <div className="mx-auto flex w-full max-w-[760px] flex-col gap-5 px-6 pt-6 pb-5">
          {!loaded && !loadError && messages.length === 0 && (
            <span className="flex items-center gap-2 text-muted">
              <Spinner /> Loading the conversation…
            </span>
          )}
          {loadError && <p className="rounded-md bg-danger-soft px-3 py-2 text-[12.5px] break-words text-danger">The conversation could not be loaded: {loadError}</p>}

          {messages.map((m) => (
            <MessageView key={m.id} message={m} links={links} onOpenNote={onOpenNote} />
          ))}

          {thinking &&
            (streaming ? (
              <div className="tutor-prose" data-testid="tutor-draft" data-role="tutor" aria-live="off">
                <Markdown markdown={streaming} links={links} onOpenNote={onOpenNote} />
                <span className="animate-pulse-dot -mt-1 block text-accent" aria-hidden="true">
                  ▍
                </span>
              </div>
            ) : (
              <div className="flex h-6 items-center gap-2 text-[12.5px] text-muted" data-testid="tutor-thinking" role="status">
                <span className="flex items-center gap-1" aria-hidden="true">
                  <span className="think-dot h-1.5 w-1.5 rounded-full bg-accent" />
                  <span className="think-dot h-1.5 w-1.5 rounded-full bg-accent" />
                  <span className="think-dot h-1.5 w-1.5 rounded-full bg-accent" />
                </span>
                {agentName(session.agent)} is thinking…
              </div>
            ))}

          {retry && session.status === "failed" && (
            <div className="flex flex-col items-start gap-2 rounded-lg border border-line bg-danger-soft px-3.5 py-3" role="alert" data-testid="tutor-error">
              <p className="text-[13px] font-medium text-fg">The tutor could not reply</p>
              <p className="text-[12.5px] leading-relaxed break-words text-danger">{session.error ?? "The agent stopped without an answer."}</p>
              <Button size="sm" icon={<RotateCcw className="h-3 w-3" />} onClick={() => void send(retryWith)} disabled={busy || noAgent} data-testid="tutor-retry">
                {retryWith === BEGIN_TEXT ? "Retry: begin the session" : "Retry"}
              </Button>
            </div>
          )}
          {retry && session.status !== "failed" && (
            <div className="flex flex-wrap items-center gap-2.5 text-[12.5px] text-muted" data-testid="tutor-stopped">
              <span>{messages.length === 0 ? "The session has not started." : "The reply was stopped."}</span>
              <Button size="sm" icon={<RotateCcw className="h-3 w-3" />} onClick={() => void send(retryWith)} disabled={busy || noAgent} data-testid="tutor-resume">
                {retryWith === BEGIN_TEXT ? "Begin the session" : "Ask again"}
              </Button>
            </div>
          )}

          {session.completed && !thinking && (
            <div className="flex items-start gap-3 rounded-lg bg-ok-soft px-4 py-3 text-ok" data-testid="tutor-completed">
              <Check className="mt-0.5 h-4 w-4 shrink-0" strokeWidth={2.5} aria-hidden="true" />
              <div className="text-[13px] leading-relaxed">
                <p className="font-semibold">Mastered at level {session.targetLevel}</p>
                <p className="opacity-90">Every subskill reached the target and the final assessment is done. The graph now shows this on the notes you studied. You can keep asking for practice.</p>
              </div>
            </div>
          )}
        </div>
      </div>

      {!atBottom && (
        <button
          type="button"
          onClick={toBottom}
          className="absolute bottom-[7.5rem] left-1/2 z-10 inline-flex h-7 -translate-x-1/2 items-center gap-1.5 rounded-full border border-line-strong bg-surface px-3 text-[12px] font-medium text-fg shadow-pop hover:bg-hover"
          data-testid="tutor-jump"
        >
          <ArrowDown className="h-3 w-3" /> Latest
        </button>
      )}

      <div className="shrink-0 border-t border-line bg-bg px-6 pt-2.5 pb-3">
        <div className="mx-auto w-full max-w-[760px]">
          <div className="mb-2 flex flex-wrap gap-1.5" role="group" aria-label="Quick actions">
            {QUICK_ACTIONS.map((a) => (
              <button
                key={a}
                type="button"
                onClick={() => void send(a)}
                disabled={busy || noAgent || retry}
                data-quick={a}
                className="h-6 rounded-full border border-line-strong px-2.5 text-[12px] text-muted transition-colors hover:border-accent hover:bg-accent-soft hover:text-fg disabled:pointer-events-none disabled:opacity-45"
              >
                {a}
              </button>
            ))}
          </div>
          <div className={cx("flex items-end gap-2 rounded-lg border bg-surface py-1.5 pr-1.5 pl-3 transition-colors focus-within:border-accent", thinking ? "border-line" : "border-line-strong")}>
            <textarea
              ref={input}
              rows={1}
              value={text}
              onChange={(e) => setText(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) {
                  e.preventDefault();
                  void submit();
                }
              }}
              disabled={thinking || noAgent}
              placeholder={noAgent ? "Install Claude Code or Codex to continue" : thinking ? "The tutor is replying…" : session.completed ? "Ask for a practice question…" : "Your answer…"}
              aria-label="Your message"
              data-testid="tutor-input"
              className="no-ring max-h-[132px] min-h-[24px] min-w-0 flex-1 resize-none self-center bg-transparent text-[14px] leading-[1.5] outline-none placeholder:text-faint disabled:opacity-60"
            />
            {thinking ? (
              <Button variant="danger" icon={<Square className="h-3 w-3" fill="currentColor" />} onClick={stop} data-testid="tutor-stop">
                Stop
              </Button>
            ) : (
              <Button variant="primary" icon={sending ? <Spinner /> : <ArrowUp className="h-3.5 w-3.5" />} onClick={() => void submit()} disabled={!text.trim() || sending || noAgent} data-testid="tutor-send">
                Send
              </Button>
            )}
          </div>
          <p className="mt-1.5 text-[11.5px] text-faint">Enter to send · Shift+Enter for a new line</p>
        </div>
      </div>
    </section>
  );
}

const MessageView = memo(function MessageView({ message: m, links, onOpenNote }: { message: TutorMessage; links: readonly NoteRef[]; onOpenNote: (id: string) => void }) {
  if (m.role === "user") {
    return (
      <div className="flex justify-end" data-message={m.id} data-role="user">
        <p className="max-w-[82%] rounded-xl rounded-br-sm bg-raised px-3.5 py-2 text-[14px] leading-[1.55] break-words whitespace-pre-wrap text-fg">{m.text}</p>
      </div>
    );
  }
  return (
    <div className="tutor-prose" data-message={m.id} data-role="tutor">
      <Markdown markdown={m.text} links={links} onOpenNote={onOpenNote} />
    </div>
  );
});
