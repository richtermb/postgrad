import { CheckCircle2, Flame, Layers } from "lucide-react";
import { useCallback, useEffect, useRef, useState } from "react";
import { KindIcon } from "../components/NotePanel";
import { Button, Kbd, Spinner, cx } from "../components/ui";
import { api } from "../lib/api";
import { plural } from "../lib/format";
import { errorMessage, useApp } from "../lib/store";
import type { Card, Rating } from "../lib/types";
import { Markdown } from "../components/Markdown";
import type { NoteRef } from "../lib/types";

const NO_LINKS: readonly NoteRef[] = [];

const RATINGS: { rating: Rating; label: string; hint: string; tone: string }[] = [
  { rating: 1, label: "Again", hint: "Forgot it", tone: "text-danger" },
  { rating: 2, label: "Hard", hint: "Barely", tone: "text-warn" },
  { rating: 3, label: "Good", hint: "Recalled", tone: "text-fg" },
  { rating: 4, label: "Easy", hint: "Instantly", tone: "text-ok" },
];

/** A card answered "Again"/"Hard" comes back within minutes; keep it in this session's queue. */
const REQUEUE_WINDOW_MS = 15 * 60_000;

export function ReviewScreen({ onOpenNote, onGoToGraph }: { onOpenNote: (id: string) => void; onGoToGraph: () => void }) {
  const { stats, refreshStats, refreshGraph, toast, vaultVersion } = useApp();
  const [queue, setQueue] = useState<Card[] | null>(null);
  const [revealed, setRevealed] = useState(false);
  const [done, setDone] = useState(0);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const busyRef = useRef(false);

  const load = useCallback(async () => {
    try {
      const cards = await api.listDueCards(200);
      setQueue(cards);
      setError(null);
    } catch (e) {
      setError(errorMessage(e));
    }
  }, []);

  useEffect(() => {
    void load();
    void refreshStats().catch(() => undefined);
  }, [load, refreshStats]);

  // New cards written by the agent while the session is idle should show up.
  const idle = queue !== null && queue.length === 0;
  useEffect(() => {
    if (idle && vaultVersion > 0) void load();
  }, [vaultVersion, idle, load]);

  const card = queue?.[0] ?? null;

  const grade = useCallback(
    async (rating: Rating) => {
      if (!card || busyRef.current) return;
      busyRef.current = true;
      setBusy(true);
      try {
        const next = await api.gradeCard(card.id, rating);
        const soon = next.due !== null && (next.state === "learning" || next.state === "relearning") && Date.parse(next.due) - Date.now() <= REQUEUE_WINDOW_MS;
        const rest = [...(queue ?? []).slice(1), ...(soon ? [next] : [])];
        setQueue(rest);
        setDone((d) => d + 1);
        setRevealed(false);
        void refreshStats().catch(() => undefined);
        void refreshGraph().catch(() => undefined);
        if (rest.length === 0) await load(); // anything else that became due meanwhile
      } catch (e) {
        toast({ tone: "error", title: "Could not save that answer", body: errorMessage(e) });
      } finally {
        busyRef.current = false;
        setBusy(false);
      }
    },
    [card, queue, load, refreshGraph, refreshStats, toast],
  );

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.metaKey || e.ctrlKey || e.altKey) return;
      const t = e.target;
      if (t instanceof HTMLElement && (/^(INPUT|TEXTAREA|SELECT)$/.test(t.tagName) || t.isContentEditable)) return;
      if (!card) return;
      if (e.key === " " || e.key === "Enter") {
        if (t instanceof HTMLElement && (t.tagName === "BUTTON" || t.tagName === "A") && e.key === "Enter") return;
        e.preventDefault();
        if (!revealed) setRevealed(true);
        else if (e.key === " ") void grade(3);
      } else if (revealed && /^[1-4]$/.test(e.key)) {
        e.preventDefault();
        void grade(Number(e.key) as Rating);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [card, revealed, grade]);

  const remaining = queue?.length ?? 0;
  const total = done + remaining;

  return (
    <div className="flex h-full min-w-0 flex-1 flex-col bg-bg" data-testid="review-screen">
      <header className="flex h-11 shrink-0 items-center gap-5 border-b border-line px-5">
        <h1 className="text-[13px] font-semibold">Review</h1>
        <dl className="ml-auto flex items-center gap-5 text-[12px] text-muted">
          <Stat label="Due" value={stats?.dueNow} testid="stat-due" />
          <Stat label="New" value={stats?.newAvailable} testid="stat-new" />
          <Stat label="Reviewed today" value={stats?.reviewedToday} testid="stat-reviewed" />
          <div className="flex items-center gap-1.5" title="Consecutive days with at least one review">
            <Flame className={cx("h-3.5 w-3.5", (stats?.streakDays ?? 0) > 0 ? "text-warn" : "text-faint")} aria-hidden="true" />
            <dt className="sr-only">Streak</dt>
            <dd className="font-medium text-fg tabular-nums" data-testid="stat-streak">
              {stats ? plural(stats.streakDays, "day") : "–"}
            </dd>
          </div>
        </dl>
      </header>

      {total > 0 && remaining > 0 && (
        <div className="h-0.5 shrink-0 bg-line" role="progressbar" aria-valuemin={0} aria-valuemax={total} aria-valuenow={done} aria-label="Session progress">
          <div className="h-full bg-accent transition-[width] duration-200" style={{ width: `${(done / total) * 100}%` }} />
        </div>
      )}

      <div className="flex min-h-0 flex-1 flex-col items-center overflow-y-auto px-6">
        {error ? (
          <div className="m-auto max-w-sm text-center">
            <p className="font-medium text-fg">Could not load your cards</p>
            <p className="mt-1 break-words text-muted">{error}</p>
            <Button className="mt-4" onClick={() => void load()}>
              Try again
            </Button>
          </div>
        ) : queue === null ? (
          <div className="m-auto flex items-center gap-2 text-muted">
            <Spinner /> Loading cards…
          </div>
        ) : card ? (
          <div className="my-auto flex w-full max-w-[640px] flex-col py-8">
            <div className="mb-3 flex items-center justify-between gap-4 text-[12px] text-muted">
              <button type="button" onClick={() => onOpenNote(card.noteId)} className="flex min-w-0 items-center gap-1.5 rounded hover:text-fg" title="Open the note this card came from" data-testid="card-note-link">
                <KindIcon kind="concept" className="h-3 w-3" />
                <span className="truncate underline decoration-line-strong underline-offset-2">{card.noteTitle}</span>
              </button>
              <span className="shrink-0 tabular-nums" data-testid="session-progress">
                {done + 1} of {total}
                {card.state === "new" && <span className="ml-2 text-accent">new</span>}
                {card.lapses > 0 && <span className="ml-2 text-faint">{plural(card.lapses, "lapse")}</span>}
              </span>
            </div>

            <div className="rounded-xl border border-line bg-surface" data-testid="review-card" data-card-id={card.id}>
              <div className="px-7 pt-7 pb-6">
                <div className="text-[19px] leading-[1.45] font-medium tracking-[-0.005em] text-balance text-fg" data-testid="card-question">
                  <Markdown compact markdown={card.question} links={NO_LINKS} onOpenNote={onOpenNote} />
                </div>
              </div>
              {revealed ? (
                <div className="animate-fade border-t border-line px-7 pt-5 pb-7">
                  <div className="text-[16px] leading-[1.6] text-fg" data-testid="card-answer">
                    <Markdown compact markdown={card.answer} links={NO_LINKS} onOpenNote={onOpenNote} />
                  </div>
                </div>
              ) : (
                <div className="border-t border-dashed border-line px-7 py-5 text-[13px] text-faint">Try to recall the answer before revealing it.</div>
              )}
            </div>

            <div className="mt-4 h-[52px]">
              {revealed ? (
                <div className="grid grid-cols-4 gap-2" role="group" aria-label="How well did you remember?">
                  {RATINGS.map((r) => (
                    <button
                      key={r.rating}
                      type="button"
                      disabled={busy}
                      onClick={() => void grade(r.rating)}
                      data-rating={r.rating}
                      className="flex h-[52px] flex-col items-center justify-center gap-0.5 rounded-lg border border-line-strong bg-surface transition-colors hover:bg-hover disabled:opacity-50"
                    >
                      <span className={cx("flex items-center gap-1.5 text-[13px] font-semibold", r.tone)}>
                        {r.label} <Kbd>{r.rating}</Kbd>
                      </span>
                      <span className="text-[11px] text-faint">{r.hint}</span>
                    </button>
                  ))}
                </div>
              ) : (
                <button
                  type="button"
                  onClick={() => setRevealed(true)}
                  data-testid="reveal"
                  className="flex h-[52px] w-full items-center justify-center gap-2 rounded-lg bg-accent text-[14px] font-semibold text-accent-fg transition-colors hover:bg-accent-strong"
                >
                  Show answer
                  <span className="rounded border border-current/30 px-1.5 text-[11px] font-medium opacity-80">Space</span>
                </button>
              )}
            </div>
          </div>
        ) : (
          <div className="m-auto max-w-[400px] py-10 text-center" data-testid="review-done">
            {stats && stats.totalCards === 0 ? (
              <>
                <Layers className="mx-auto h-7 w-7 text-faint" strokeWidth={1.5} aria-hidden="true" />
                <h2 className="mt-4 text-[18px] font-semibold tracking-[-0.01em]">No flashcards yet</h2>
                <p className="mt-2 text-[14px] leading-relaxed text-muted">Cards are written along with your notes. Capture something you are reading and they will appear here when the agent has processed it.</p>
              </>
            ) : (
              <>
                <CheckCircle2 className="mx-auto h-7 w-7 text-ok" strokeWidth={1.5} aria-hidden="true" />
                <h2 className="mt-4 text-[18px] font-semibold tracking-[-0.01em]">All caught up</h2>
                <p className="mt-2 text-[14px] leading-relaxed text-muted">
                  {stats && stats.reviewedToday > 0 ? `You reviewed ${plural(stats.reviewedToday, "card")} today.` : "Nothing is due right now."}{" "}
                  {stats && stats.streakDays > 1 ? `That is ${stats.streakDays} days in a row.` : ""} Cards come back when you are about to forget them.
                </p>
              </>
            )}
            <Button className="mt-6" onClick={onGoToGraph}>
              Back to the graph
            </Button>
          </div>
        )}
      </div>
    </div>
  );
}

function Stat({ label, value, testid }: { label: string; value: number | undefined; testid: string }) {
  return (
    <div className="flex items-baseline gap-1.5">
      <dt>{label}</dt>
      <dd className="font-medium text-fg tabular-nums" data-testid={testid}>
        {value ?? "–"}
      </dd>
    </div>
  );
}
