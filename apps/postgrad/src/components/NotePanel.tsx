import { ArrowLeft, ExternalLink, FileText, Globe, Inbox, Lightbulb, MessagesSquare, StickyNote, Trash2, X } from "lucide-react";
import { useCallback, useEffect, useRef, useState } from "react";
import { api } from "../lib/api";
import { dueLabel, hostOf, fileName, plural } from "../lib/format";
import { errorMessage, useApp } from "../lib/store";
import { levelLabel, masteryFraction } from "../lib/tutor";
import type { Card, Note, NoteKind, NoteRef, NoteSource } from "../lib/types";
import { noteBody } from "../lib/wikilinks";
import { Markdown } from "./Markdown";
import { Button, IconButton, Pill, SectionLabel, Spinner, cx } from "./ui";

const NO_CARD_LINKS: readonly NoteRef[] = [];
const noop = () => undefined;

export function KindIcon({ kind, className }: { kind: NoteKind | string; className?: string }) {
  const Icon = kind === "concept" ? Lightbulb : kind === "source" ? FileText : StickyNote;
  return <Icon className={cx("h-3.5 w-3.5 shrink-0", kind === "concept" ? "text-accent" : kind === "source" ? "text-warn" : "text-faint", className)} aria-hidden="true" />;
}

type Props = {
  noteId: string;
  onOpenNote: (id: string) => void;
  onClose: () => void;
  canGoBack: boolean;
  onBack: () => void;
  /** Start a tutor session on this note and the concepts it is linked with. */
  onTeach: (noteId: string) => Promise<void>;
  /** Show a capture in the Inbox (from a note's sources). */
  onOpenCapture: (captureId: string) => void;
};

/** Tutor mastery of a note as a small ring and "n/5". */
export function MasteryChip({ mastery, className }: { mastery: number | null | undefined; className?: string }) {
  const f = masteryFraction(mastery);
  if (f === null) return null;
  const level = Math.round(f * 5);
  const c = 2 * Math.PI * 5;
  return (
    <Pill tone={level >= 4 ? "ok" : "neutral"} className={className}>
      <span className="inline-flex items-center gap-1" title={`Tutor mastery: level ${level} of 5 — ${levelLabel(level)}`} data-testid="mastery-chip" data-level={level}>
        <svg viewBox="0 0 14 14" className="h-3 w-3 -rotate-90" aria-hidden="true">
          <circle cx="7" cy="7" r="5" fill="none" stroke="currentColor" strokeOpacity="0.25" strokeWidth="2" />
          <circle cx="7" cy="7" r="5" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeDasharray={`${f * c} ${c}`} />
        </svg>
        <span className="sr-only">Tutor mastery </span>
        {level}/5
      </span>
    </Pill>
  );
}

export function NotePanel({ noteId, onOpenNote, onClose, canGoBack, onBack, onTeach, onOpenCapture }: Props) {
  const { vaultVersion, tutorVersion, attempt, status, graph, captures } = useApp();
  const [teaching, setTeaching] = useState(false);
  const [note, setNote] = useState<Note | null>(null);
  const [error, setError] = useState<string | null>(null);
  const scroller = useRef<HTMLDivElement>(null);
  const shownId = useRef<string | null>(null);

  useEffect(() => {
    let cancelled = false;
    setError(null);
    api
      .getNote(noteId)
      .then((n) => {
        if (cancelled) return;
        setNote(n);
        if (shownId.current !== n.id) scroller.current?.scrollTo({ top: 0 });
        shownId.current = n.id;
      })
      .catch((e) => {
        if (!cancelled) setError(errorMessage(e));
      });
    return () => {
      cancelled = true;
    };
  }, [noteId, vaultVersion, tutorVersion]);

  // The note left the vault while it was open: a graph chat merged it into another or deleted it.
  const gone = graph !== null && !graph.nodes.some((n) => n.id === noteId);
  const loading = !error && note?.id !== noteId;
  const current = note?.id === noteId && !(gone && error) ? note : null;

  const openExternal = useCallback(() => void attempt("Could not open the note", () => api.openNoteExternal(noteId)), [attempt, noteId]);

  return (
    <aside
      aria-label="Note"
      data-testid="note-panel"
      className="flex h-full w-[clamp(340px,38vw,560px)] shrink-0 flex-col border-l border-line bg-surface"
    >
      <header className="flex h-11 shrink-0 items-center gap-1 border-b border-line px-2">
        <IconButton label="Back" onClick={onBack} disabled={!canGoBack}>
          <ArrowLeft className="h-4 w-4" />
        </IconButton>
        <div className="flex min-w-0 flex-1 items-center gap-1.5 px-1 text-[12px] text-faint">
          {current && (
            <>
              <KindIcon kind={current.kind} />
              <span className="truncate" title={current.path}>
                {current.id}.md
              </span>
            </>
          )}
        </div>
        {current && <MasteryChip mastery={current.mastery} />}
        <Button
          size="sm"
          icon={teaching ? <Spinner className="h-3 w-3" /> : <MessagesSquare className="h-3.5 w-3.5" />}
          onClick={() => {
            setTeaching(true);
            void onTeach(noteId).finally(() => setTeaching(false));
          }}
          disabled={!current || teaching || !status?.activeAgent}
          title={status?.activeAgent ? "Start a tutor session on this note and the concepts it links to" : "No agent CLI found — the tutor needs Claude Code or Codex"}
          data-testid="teach-me"
        >
          Teach me this
        </Button>
        <IconButton label="Open in editor" onClick={openExternal} disabled={!current}>
          <ExternalLink className="h-3.5 w-3.5" />
        </IconButton>
        <IconButton label="Close note (Esc)" onClick={onClose}>
          <X className="h-4 w-4" />
        </IconButton>
      </header>

      <div ref={scroller} className="min-h-0 flex-1 overflow-y-auto">
        {error && gone ? (
          <div className="p-6" data-testid="note-gone">
            <Trash2 className="h-5 w-5 text-faint" strokeWidth={1.5} aria-hidden="true" />
            <p className="mt-3 font-medium text-fg">This note is no longer in your vault.</p>
            <p className="mt-1 leading-relaxed text-muted">
              It was merged into another note or moved to the trash{note?.id === noteId ? ` (“${note.title}”)` : ""}. Nothing is erased: the file is in <code className="font-mono text-[12px]">.trash/</code> in your vault folder.
            </p>
            <Button className="mt-4" onClick={onClose} data-testid="note-gone-close">
              Close
            </Button>
          </div>
        ) : error ? (
          <div className="p-6 text-muted">
            <p className="font-medium text-fg">This note could not be loaded.</p>
            <p className="mt-1 break-words">{error}</p>
          </div>
        ) : !current ? (
          <div className="flex items-center gap-2 p-6 text-muted">{loading && <Spinner />} Loading…</div>
        ) : (
          <article className="animate-fade px-6 pt-5 pb-10" data-note-id={current.id}>
            <h1 className="text-[22px] leading-tight font-semibold tracking-[-0.015em] text-balance break-words" data-testid="note-title">
              {current.title}
            </h1>
            <NoteMeta note={current} />
            <div className="mt-5">
              <Markdown markdown={noteBody(current.markdown, current.title)} links={current.links} onOpenNote={onOpenNote} />
            </div>

            <Sources sources={current.sources ?? []} knownCaptures={captures} onOpenCapture={onOpenCapture} />
            <RefList title="Links" refs={current.links} onOpenNote={onOpenNote} empty="This note does not link to other notes yet." testid="note-links" />
            <RefList title="Backlinks" refs={current.backlinks} onOpenNote={onOpenNote} empty="No other notes link here yet." testid="note-backlinks" />

            <section className="mt-7">
              <SectionLabel>Flashcards{current.cards.length > 0 && <span className="ml-1.5 font-normal tracking-normal normal-case">{current.cards.length}</span>}</SectionLabel>
              {current.cards.length === 0 ? (
                <p className="mt-2 text-muted">{current.kind === "source" ? "Cards live on the concept notes written from this source." : "No flashcards for this note."}</p>
              ) : (
                <ul className="mt-2 flex flex-col gap-1.5">
                  {current.cards.map((c) => (
                    <CardRow key={c.id} card={c} />
                  ))}
                </ul>
              )}
            </section>
          </article>
        )}
      </div>
    </aside>
  );
}

function NoteMeta({ note }: { note: Note }) {
  const fm = note.frontmatter;
  const tags = Array.isArray(fm.tags) ? fm.tags.filter((t): t is string => typeof t === "string") : [];
  const url = typeof fm.url === "string" ? fm.url : null;
  const doc = typeof fm.document === "string" ? fm.document : null;
  const captured = typeof fm.captured === "string" ? fm.captured : typeof fm.created === "string" ? fm.created : null;
  const due = note.cards.filter((c) => dueLabel(c) === "due").length;
  return (
    <div className="mt-2.5 flex flex-wrap items-center gap-x-2 gap-y-1.5 text-[12px] text-muted">
      <span className="capitalize">{note.kind}</span>
      {captured && <span className="text-faint">· {captured}</span>}
      {url && (
        <a href={url} target="_blank" rel="noreferrer noopener" className="max-w-[16rem] truncate text-accent hover:underline" title={url}>
          {hostOf(url) ?? url}
        </a>
      )}
      {doc && (
        <span className="max-w-[16rem] truncate" title={doc}>
          {fileName(doc)}
        </span>
      )}
      {due > 0 && <Pill tone="danger">{plural(due, "card")} due</Pill>}
      {tags.map((t) => (
        <Pill key={t}>#{t}</Pill>
      ))}
    </div>
  );
}

/** Where the note's content came from: each page or document, and the capture that brought it in. */
function Sources({ sources, knownCaptures, onOpenCapture }: { sources: NoteSource[]; knownCaptures: { id: string }[]; onOpenCapture: (id: string) => void }) {
  if (sources.length === 0) return null;
  return (
    <section className="mt-7" data-testid="note-sources">
      <SectionLabel>
        Sources<span className="ml-1.5 font-normal tracking-normal normal-case">{sources.length}</span>
      </SectionLabel>
      <ul className="mt-2 flex flex-col gap-1">
        {sources.map((s, i) => {
          const host = hostOf(s.url);
          const title = s.title.trim() || host || "Untitled source";
          const capture = s.capture && knownCaptures.some((c) => c.id === s.capture) ? s.capture : null;
          const Icon = s.url ? Globe : FileText;
          return (
            <li key={`${i}:${s.url ?? s.title}`} className="flex min-w-0 items-center gap-2 text-[13px]" data-source={s.url ?? s.title}>
              <Icon className="h-3.5 w-3.5 shrink-0 text-faint" aria-hidden="true" />
              {s.url ? (
                <a href={s.url} target="_blank" rel="noreferrer noopener" className="min-w-0 truncate text-accent hover:underline" title={s.url}>
                  {title}
                </a>
              ) : (
                <span className="min-w-0 truncate text-fg" title={title}>
                  {title}
                </span>
              )}
              {host && host !== title && <span className="hidden shrink-0 text-[12px] text-faint sm:inline">{host}</span>}
              {capture && (
                <button
                  type="button"
                  onClick={() => onOpenCapture(capture)}
                  title="Show the capture this came from in the Inbox"
                  data-source-capture={capture}
                  className="ml-auto inline-flex h-5.5 shrink-0 items-center gap-1 rounded-md px-1.5 text-[12px] text-muted hover:bg-hover hover:text-fg"
                >
                  <Inbox className="h-3 w-3" aria-hidden="true" /> Capture
                </button>
              )}
            </li>
          );
        })}
      </ul>
    </section>
  );
}

function RefList({ title, refs, onOpenNote, empty, testid }: { title: string; refs: NoteRef[]; onOpenNote: (id: string) => void; empty: string; testid: string }) {
  return (
    <section className="mt-7" data-testid={testid}>
      <SectionLabel>
        {title}
        {refs.length > 0 && <span className="ml-1.5 font-normal tracking-normal normal-case">{refs.length}</span>}
      </SectionLabel>
      {refs.length === 0 ? (
        <p className="mt-2 text-muted">{empty}</p>
      ) : (
        <div className="mt-2 flex flex-wrap gap-1.5">
          {refs.map((r) => (
            <button
              key={r.id}
              type="button"
              onClick={() => onOpenNote(r.id)}
              title={r.title}
              data-ref={r.id}
              className="inline-flex h-6 max-w-full items-center gap-1.5 rounded-md border border-line bg-raised px-2 text-[12px] text-fg transition-colors hover:border-line-strong hover:bg-hover"
            >
              <KindIcon kind={r.id.startsWith("sources/") ? "source" : r.id.startsWith("concepts/") ? "concept" : "other"} className="h-3 w-3" />
              <span className="truncate">{r.title}</span>
            </button>
          ))}
        </div>
      )}
    </section>
  );
}

function CardRow({ card }: { card: Card }) {
  const [open, setOpen] = useState(false);
  const label = dueLabel(card);
  return (
    <li className="rounded-lg border border-line bg-bg">
      <button type="button" onClick={() => setOpen((o) => !o)} aria-expanded={open} className="flex w-full items-start gap-3 px-3 py-2 text-left">
        <span className="min-w-0 flex-1 text-[13px] leading-snug text-fg">
          <Markdown compact markdown={card.question} links={NO_CARD_LINKS} onOpenNote={noop} />
        </span>
        <Pill tone={label === "due" ? "danger" : label === "new" ? "accent" : "neutral"} className="mt-px">
          {label}
        </Pill>
      </button>
      {open && (
        <div className="animate-fade border-t border-line px-3 py-2 text-[13px] leading-snug text-muted">
          <Markdown compact markdown={card.answer} links={NO_CARD_LINKS} onOpenNote={noop} />
        </div>
      )}
    </li>
  );
}
