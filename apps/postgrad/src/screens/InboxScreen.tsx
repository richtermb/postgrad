import { Camera, FileText, Globe, Play, RotateCcw, Square, Trash2 } from "lucide-react";
import { Fragment, useEffect, useMemo, useRef, useState } from "react";
import { NoAgentNotice } from "../components/NoAgentNotice";
import { ScreenRecordingBanner } from "../components/ScreenRecordingFix";
import { Button, IconButton, Pill, SectionLabel, Spinner, cx } from "../components/ui";
import { api } from "../lib/api";
import { KindIcon } from "../components/NotePanel";
import { captureMeta, captureNotes, captureTitle } from "../lib/captures";
import { clockTime, duration, plural, relativeTime } from "../lib/format";
import { hasLog, setLog, useRunLog } from "../lib/logs";
import { useApp } from "../lib/store";
import type { AgentRun, Capture, CaptureStatus, GraphNode } from "../lib/types";

const statusTone: Record<CaptureStatus, "neutral" | "accent" | "ok" | "danger"> = {
  pending: "neutral",
  processing: "accent",
  processed: "ok",
  failed: "danger",
};
const statusLabel: Record<CaptureStatus, string> = { pending: "Pending", processing: "Processing", processed: "Processed", failed: "Failed" };

export function agentName(a: "claude" | "codex"): string {
  return a === "claude" ? "Claude Code" : "Codex";
}

type Props = {
  onCapture: () => void;
  capturing: boolean;
  /** Open a note a capture produced. */
  onOpenNote: (id: string) => void;
  /** A capture to bring into view and mark (arriving from a note's sources). */
  focusCaptureId: string | null;
};

const NO_NODES: GraphNode[] = [];

export function InboxScreen({ onCapture, capturing, onOpenNote, focusCaptureId }: Props) {
  const { captures, runs, status, attempt, refreshCaptures, graph } = useApp();
  const [selectedRun, setSelectedRun] = useState<string | null>(null);
  const [starting, setStarting] = useState(false);

  const running = runs.find((r) => r.status === "running") ?? null;
  const pending = captures.filter((c) => c.status === "pending").length;
  const noAgent = status !== null && status.activeAgent === null;
  const sortedRuns = useMemo(() => [...runs].sort((a, b) => Date.parse(b.startedAt) - Date.parse(a.startedAt)), [runs]);
  const shownRun = sortedRuns.find((r) => r.id === selectedRun) ?? running ?? sortedRuns[0] ?? null;

  // Follow a run as soon as it starts.
  useEffect(() => {
    if (running) setSelectedRun(running.id);
  }, [running?.id]); // eslint-disable-line react-hooks/exhaustive-deps

  const process = async () => {
    setStarting(true);
    await attempt("Could not start processing", () => api.processInbox());
    setStarting(false);
  };
  const cancel = () => void attempt("Could not cancel the run", () => api.cancelAgentRun());
  const retry = (c: Capture) => void attempt("Could not retry the capture", () => api.retryCapture(c.id));
  const remove = (c: Capture) => void attempt("Could not delete the capture", () => api.deleteCapture(c.id).then(refreshCaptures));

  return (
    <div className="flex h-full min-w-0 flex-1 flex-col bg-bg" data-testid="inbox-screen">
      <header className="flex h-11 shrink-0 items-center gap-3 border-b border-line px-5">
        <h1 className="text-[13px] font-semibold">Inbox</h1>
        <span className="truncate text-[12px] text-muted" data-testid="inbox-summary">
          {captures.length === 0 ? "No captures" : `${plural(captures.length, "capture")}${pending ? ` · ${pending} waiting` : ""}`}
        </span>
        <div className="ml-auto flex items-center gap-2">
          <Button icon={capturing ? <Spinner /> : <Camera className="h-3.5 w-3.5" />} onClick={onCapture} disabled={capturing} data-testid="capture-now">
            Capture now
          </Button>
          {running ? (
            <Button variant="danger" icon={<Square className="h-3 w-3" fill="currentColor" />} onClick={cancel} data-testid="cancel-run">
              Cancel run
            </Button>
          ) : (
            <Button
              variant="primary"
              icon={starting ? <Spinner /> : <Play className="h-3 w-3" fill="currentColor" />}
              onClick={() => void process()}
              disabled={pending === 0 || noAgent || starting}
              title={noAgent ? "No agent CLI found" : pending === 0 ? "Nothing is waiting to be processed" : undefined}
              data-testid="process-now"
            >
              Process now{pending > 0 ? ` (${pending})` : ""}
            </Button>
          )}
        </div>
      </header>

      <ScreenRecordingBanner />
      {noAgent && <NoAgentNotice purpose="postgrad uses a coding agent installed on this Mac to turn captures into notes. Captures are kept here until one is available." />}

      <div className="grid min-h-0 flex-1 grid-cols-[minmax(0,1fr)_minmax(320px,42%)]">
        <section className="min-h-0 overflow-y-auto" aria-label="Captures">
          {captures.length === 0 ? (
            <div className="flex h-full items-center justify-center p-8">
              <div className="max-w-[340px] text-center">
                <Camera className="mx-auto h-6 w-6 text-faint" strokeWidth={1.5} aria-hidden="true" />
                <p className="mt-3 font-medium text-fg">No captures yet</p>
                <p className="mt-1 leading-relaxed text-muted">Shake the mouse for a couple of seconds over something you are reading, or press Capture now. It will show up here.</p>
              </div>
            </div>
          ) : (
            <ul className="divide-y divide-line">
              {captures.map((c) => (
                <CaptureRow key={c.id} capture={c} nodes={graph?.nodes ?? NO_NODES} focused={c.id === focusCaptureId} onRetry={retry} onDelete={remove} onOpenNote={onOpenNote} />
              ))}
            </ul>
          )}
        </section>

        <section className="flex min-h-0 flex-col border-l border-line bg-surface" aria-label="Agent activity">
          <div className="flex h-9 shrink-0 items-center justify-between border-b border-line px-4">
            <SectionLabel>Agent activity</SectionLabel>
            {status?.activeAgent && (
              <span className="truncate text-[11.5px] text-faint" title={status.agents[status.activeAgent] ?? undefined}>
                using {agentName(status.activeAgent)}
              </span>
            )}
          </div>
          {sortedRuns.length === 0 ? (
            <p className="p-4 leading-relaxed text-muted">No agent runs yet. When captures are processed, the agent's progress streams here.</p>
          ) : (
            <>
              <ul className="max-h-[38%] shrink-0 overflow-y-auto border-b border-line py-1" data-testid="run-list">
                {sortedRuns.map((r) => (
                  <li key={r.id}>
                    <button
                      type="button"
                      onClick={() => setSelectedRun(r.id)}
                      aria-current={shownRun?.id === r.id}
                      data-run={r.id}
                      data-status={r.status}
                      className={cx("flex w-full items-center gap-2.5 px-4 py-1.5 text-left transition-colors hover:bg-hover", shownRun?.id === r.id && "bg-raised")}
                    >
                      <RunDot status={r.status} />
                      <span className="min-w-0 flex-1 truncate text-fg">
                        {r.kind === "ingest" ? `Process ${plural(r.captureIds.length, "capture")}` : "Reorganize vault"}
                      </span>
                      <span className="shrink-0 text-[11.5px] text-faint">{agentName(r.agent)}</span>
                      <span className="w-14 shrink-0 text-right text-[11.5px] text-faint tabular-nums">{relativeTime(r.startedAt)}</span>
                    </button>
                  </li>
                ))}
              </ul>
              {shownRun && <RunDetail run={shownRun} />}
            </>
          )}
        </section>
      </div>
    </div>
  );
}

function CaptureRow({
  capture: c,
  nodes,
  focused,
  onRetry,
  onDelete,
  onOpenNote,
}: {
  capture: Capture;
  nodes: readonly GraphNode[];
  focused: boolean;
  onRetry: (c: Capture) => void;
  onDelete: (c: Capture) => void;
  onOpenNote: (id: string) => void;
}) {
  const src = api.screenshotSrc(c);
  const [broken, setBroken] = useState(false);
  const row = useRef<HTMLLIElement>(null);
  const title = captureTitle(c);
  const meta = captureMeta(c);
  const notes = useMemo(() => captureNotes(c, nodes), [c, nodes]);

  useEffect(() => {
    if (focused) row.current?.scrollIntoView({ block: "center" });
  }, [focused]);

  return (
    <li ref={row} className={cx("group flex items-start gap-3.5 px-5 py-3", focused && "bg-accent-soft")} data-capture={c.id} data-status={c.status} data-focused={focused || undefined} data-untitled={title.placeholder || undefined}>
      <div className="h-[60px] w-24 shrink-0 overflow-hidden rounded-md border border-line bg-raised">
        {src && !broken ? (
          <img src={src} alt="" loading="lazy" onError={() => setBroken(true)} className="h-full w-full object-cover object-top" />
        ) : (
          <div className="flex h-full items-center justify-center text-faint">
            <Camera className="h-4 w-4" strokeWidth={1.5} />
          </div>
        )}
      </div>
      <div className="min-w-0 flex-1">
        <div className="flex items-start gap-3">
          <p className={cx("min-w-0 flex-1 truncate text-[13.5px]", title.placeholder ? "text-faint italic" : "font-medium text-fg")} title={title.placeholder ? undefined : title.text} data-testid="capture-title">
            {title.text}
          </p>
          <IconButton
            label="Delete capture"
            onClick={() => onDelete(c)}
            disabled={c.status === "processing"}
            data-action="delete"
            className="-my-1 h-6 w-6 opacity-0 group-focus-within:opacity-100 group-hover:opacity-100 hover:text-danger"
          >
            <Trash2 className="h-3.5 w-3.5" />
          </IconButton>
          <Pill tone={statusTone[c.status]} className="mt-px">
            {c.status === "processing" && <Spinner className="h-2.5 w-2.5" />}
            {statusLabel[c.status]}
          </Pill>
        </div>
        {/* Only the parts that have something to say, so a missing app or URL leaves no stray separator. */}
        <div className="mt-0.5 flex min-w-0 items-center gap-1.5 text-[12px] text-muted" data-testid="capture-meta">
          {meta.map((part, i) => (
            <Fragment key={part.kind}>
              {i > 0 && (
                <span className="text-faint" aria-hidden="true">
                  ·
                </span>
              )}
              {part.kind === "host" && <Globe className="h-3 w-3 shrink-0 text-faint" aria-hidden="true" />}
              {part.kind === "document" && <FileText className="h-3 w-3 shrink-0 text-faint" aria-hidden="true" />}
              <span className={part.kind === "host" || part.kind === "document" ? "truncate" : "shrink-0"} title={part.kind === "time" ? clockTime(c.capturedAt) : part.title}>
                {part.text}
              </span>
            </Fragment>
          ))}
        </div>
        {notes.length > 0 && (
          <div className="mt-1.5 flex flex-wrap gap-1.5" data-testid="capture-notes" aria-label="Notes written from this capture">
            {notes.map((n) => (
              <button
                key={n.id}
                type="button"
                onClick={() => onOpenNote(n.id)}
                title={`Open ${n.title}`}
                data-capture-note={n.id}
                className="inline-flex h-5.5 max-w-full items-center gap-1 rounded-md border border-line bg-raised px-1.5 text-[12px] text-fg transition-colors hover:border-line-strong hover:bg-hover"
              >
                <KindIcon kind={n.id.startsWith("sources/") ? "source" : "concept"} className="h-3 w-3" />
                <span className="truncate">{n.title}</span>
              </button>
            ))}
          </div>
        )}
        {c.status === "failed" && c.error && (
          <p className="mt-1.5 line-clamp-2 text-[12px] leading-snug break-words text-danger" title={c.error} data-testid="capture-error">
            {c.error}
          </p>
        )}
        {c.status === "failed" && (
          <Button size="sm" className="mt-2" icon={<RotateCcw className="h-3 w-3" />} onClick={() => onRetry(c)} data-action="retry">
            Retry
          </Button>
        )}
      </div>
    </li>
  );
}

function RunDot({ status }: { status: AgentRun["status"] }) {
  if (status === "running") return <Spinner className="h-3 w-3 shrink-0 text-accent" />;
  return (
    <span
      className={cx("h-2 w-2 shrink-0 rounded-full", status === "succeeded" ? "bg-ok" : status === "failed" ? "bg-danger" : "bg-line-strong")}
      title={status}
      aria-label={status}
      role="img"
    />
  );
}

function RunDetail({ run }: { run: AgentRun }) {
  const lines = useRunLog(run.id);
  const box = useRef<HTMLPreElement>(null);
  const stick = useRef(true);
  const [, tick] = useState(0);

  // Fetch the stored log for runs we did not watch live (and to backfill a run already in progress).
  useEffect(() => {
    if (hasLog(run.id) && run.status !== "running") return;
    let cancelled = false;
    api
      .getAgentLog(run.id)
      .then((text) => {
        if (!cancelled && (!hasLog(run.id) || text.split("\n").length > lines.length)) setLog(run.id, text);
      })
      .catch(() => undefined);
    return () => {
      cancelled = true;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [run.id]);

  // Keep the newest line in view unless the user has scrolled up.
  useEffect(() => {
    const el = box.current;
    if (el && stick.current) el.scrollTop = el.scrollHeight;
  }, [lines, run.id]);

  useEffect(() => {
    if (run.status !== "running") return;
    const id = window.setInterval(() => tick((n) => n + 1), 1000);
    return () => window.clearInterval(id);
  }, [run.status]);

  const tone = run.status === "succeeded" ? "ok" : run.status === "failed" ? "danger" : run.status === "running" ? "accent" : "neutral";
  return (
    <div className="flex min-h-0 flex-1 flex-col" data-testid="run-detail" data-status={run.status}>
      <div className="flex shrink-0 flex-wrap items-center gap-x-2 gap-y-1 px-4 pt-3 pb-2 text-[12px] text-muted">
        <Pill tone={tone}>
          {run.status === "running" && <Spinner className="h-2.5 w-2.5" />}
          <span className="capitalize">{run.status}</span>
        </Pill>
        <span>{run.kind === "ingest" ? "Ingest" : "Reorganize"}</span>
        <span className="text-faint">·</span>
        <span>{agentName(run.agent)}</span>
        <span className="text-faint">·</span>
        <span title={clockTime(run.startedAt)}>{clockTime(run.startedAt)}</span>
        <span className="text-faint">·</span>
        <span className="tabular-nums">{duration(run.startedAt, run.finishedAt)}</span>
      </div>
      {run.summary && (
        <p className="mx-4 mb-2 shrink-0 rounded-md bg-raised px-3 py-2 text-[12.5px] leading-relaxed text-fg" data-testid="run-summary">
          {run.summary}
        </p>
      )}
      {run.error && (
        <p className="mx-4 mb-2 shrink-0 rounded-md bg-danger-soft px-3 py-2 text-[12.5px] leading-relaxed break-words text-danger" data-testid="run-error">
          {run.error}
        </p>
      )}
      <pre
        ref={box}
        onScroll={(e) => {
          const el = e.currentTarget;
          stick.current = el.scrollHeight - el.scrollTop - el.clientHeight < 24;
        }}
        tabIndex={0}
        aria-label="Agent log"
        data-testid="run-log"
        className="mx-4 mb-4 min-h-[80px] flex-1 overflow-auto rounded-md border border-line bg-bg px-3 py-2.5 font-mono text-[11.5px] leading-[1.6] whitespace-pre-wrap text-muted"
      >
        {lines.length === 0 ? (
          <span className="text-faint">{run.status === "running" ? "Waiting for the agent…" : "No log output."}</span>
        ) : (
          lines.map((l, i) => (
            <div key={i} className={cx("break-words", /^(error|Agent exited)/i.test(l) ? "text-danger" : l.startsWith("$") ? "text-fg" : undefined)}>
              {l || "\u00a0"}
            </div>
          ))
        )}
        {run.status === "running" && <span className="animate-pulse-dot text-accent">▍</span>}
      </pre>
    </div>
  );
}
