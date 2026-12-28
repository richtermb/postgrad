import { ArrowDown, ArrowUp, RotateCcw, Square } from "lucide-react";
import { memo, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type ReactNode, type RefObject } from "react";
import { errorMessage, useApp } from "../lib/store";
import { visibleMessages } from "../lib/tutor";
import { useTutor } from "../lib/tutorStore";
import type { NoteRef, TutorMessage, TutorSession } from "../lib/types";
import { Markdown } from "./Markdown";
import { Button, Spinner, cx } from "./ui";

/**
 * The parts of a conversation with the agent that the Tutor screen and the graph chat share:
 * loading a thread, following the newest text, the messages with the reply being streamed,
 * the failure/stopped notices and the composer. `tid` prefixes the test ids ("tutor" / "chat").
 */

const EMPTY: TutorMessage[] = [];

export function useWidth(ref: RefObject<HTMLElement | null>): number | null {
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

/** A session's conversation: fetched once, then kept current by events. `id` null means no session yet. */
export function useChatThread(id: string | null, session: TutorSession | null) {
  const { loadTutorThread } = useApp();
  const thread = useTutor((s) => (id ? s.threads[id] : undefined));
  const draft = useTutor((s) => (id ? s.drafts[id] : undefined));
  const activity = useTutor((s) => (id ? s.activity[id] : undefined));
  const [failed, setFailed] = useState<{ id: string; message: string } | null>(null);
  const loaded = thread?.loaded ?? false;

  useEffect(() => {
    if (!id || loaded) return;
    let cancelled = false;
    setFailed(null);
    loadTutorThread(id).catch((e) => !cancelled && setFailed({ id, message: errorMessage(e) }));
    return () => {
      cancelled = true;
    };
  }, [id, loaded, loadTutorThread]);

  const raw = thread?.messages ?? EMPTY;
  const messages = useMemo(() => visibleMessages(raw), [raw]);
  const thinking = session?.status === "thinking";
  return {
    loaded,
    loadError: failed && failed.id === id ? failed.message : null,
    /** Every message, including a resent one that is shown only once. */
    raw,
    messages,
    thinking,
    /** The reply so far, while it is being generated. */
    streaming: thinking && draft ? draft.text : null,
    /** Progress lines of the turn in flight. */
    activity: thinking ? activity : undefined,
  };
}

/** Keep a scroller at its newest content unless the reader has scrolled up to re-read something. */
export function useStickToBottom(deps: readonly unknown[]) {
  const scroller = useRef<HTMLDivElement>(null);
  const stick = useRef(true);
  const [atBottom, setAtBottom] = useState(true);

  useLayoutEffect(() => {
    const el = scroller.current;
    if (el && stick.current) el.scrollTop = el.scrollHeight;
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, deps);

  const toBottom = useCallback(() => {
    stick.current = true;
    setAtBottom(true);
    const el = scroller.current;
    if (el) el.scrollTop = el.scrollHeight;
  }, []);

  const onScroll = useCallback((e: React.UIEvent<HTMLDivElement>) => {
    const el = e.currentTarget;
    const near = el.scrollHeight - el.scrollTop - el.clientHeight < 48;
    stick.current = near;
    setAtBottom(near);
  }, []);

  return { scroller, onScroll, atBottom, toBottom };
}

export const MessageView = memo(function MessageView({ message: m, links, onOpenNote }: { message: TutorMessage; links: readonly NoteRef[]; onOpenNote: (id: string) => void }) {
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

type MessagesProps = {
  tid: string;
  messages: readonly TutorMessage[];
  links: readonly NoteRef[];
  onOpenNote: (id: string) => void;
  thinking: boolean;
  streaming: string | null;
  /** Shown beside the dots while nothing has been streamed yet, e.g. "Claude Code is thinking…". */
  thinkingLabel: string;
  activity?: readonly string[];
};

/** The messages so far, then the reply being streamed — or, before its first word, what the agent is doing. */
export function ChatMessages({ tid, messages, links, onOpenNote, thinking, streaming, thinkingLabel, activity }: MessagesProps) {
  return (
    <>
      {messages.map((m) => (
        <MessageView key={m.id} message={m} links={links} onOpenNote={onOpenNote} />
      ))}
      {thinking &&
        (streaming ? (
          <div className="tutor-prose" data-testid={`${tid}-draft`} data-role="tutor" aria-live="off">
            <Markdown markdown={streaming} links={links} onOpenNote={onOpenNote} />
            <span className="animate-pulse-dot -mt-1 block text-accent" aria-hidden="true">
              ▍
            </span>
          </div>
        ) : (
          <div data-testid={`${tid}-thinking`} role="status">
            <div className="flex h-6 items-center gap-2 text-[12.5px] text-muted">
              <span className="flex items-center gap-1" aria-hidden="true">
                <span className="think-dot h-1.5 w-1.5 rounded-full bg-accent" />
                <span className="think-dot h-1.5 w-1.5 rounded-full bg-accent" />
                <span className="think-dot h-1.5 w-1.5 rounded-full bg-accent" />
              </span>
              {thinkingLabel}
            </div>
            {activity && activity.length > 0 && (
              <ul className="mt-1 ml-[3px] flex flex-col gap-0.5 border-l border-line pl-3 font-mono text-[11.5px] leading-[1.55]" data-testid={`${tid}-activity`}>
                {activity.map((line, i) => (
                  <li key={`${i}:${line}`} className={cx("truncate", i === activity.length - 1 ? "text-muted" : "text-faint")} title={line}>
                    {line}
                  </li>
                ))}
              </ul>
            )}
          </div>
        ))}
    </>
  );
}

/** A turn that failed (with its error and Retry), or one that was stopped (with a way to ask again). */
export function ChatRetry({
  tid,
  failed,
  error,
  failedTitle,
  stoppedText,
  retryLabel,
  resumeLabel,
  onRetry,
  disabled,
}: {
  tid: string;
  failed: boolean;
  error: string | null;
  failedTitle: string;
  stoppedText: string;
  retryLabel: string;
  resumeLabel: string;
  onRetry: () => void;
  disabled: boolean;
}) {
  if (failed) {
    return (
      <div className="flex flex-col items-start gap-2 rounded-lg border border-line bg-danger-soft px-3.5 py-3" role="alert" data-testid={`${tid}-error`}>
        <p className="text-[13px] font-medium text-fg">{failedTitle}</p>
        <p className="text-[12.5px] leading-relaxed break-words text-danger">{error ?? "The agent stopped without an answer."}</p>
        <Button size="sm" icon={<RotateCcw className="h-3 w-3" />} onClick={onRetry} disabled={disabled} data-testid={`${tid}-retry`}>
          {retryLabel}
        </Button>
      </div>
    );
  }
  return (
    <div className="flex flex-wrap items-center gap-2.5 text-[12.5px] text-muted" data-testid={`${tid}-stopped`}>
      <span>{stoppedText}</span>
      <Button size="sm" icon={<RotateCcw className="h-3 w-3" />} onClick={onRetry} disabled={disabled} data-testid={`${tid}-resume`}>
        {resumeLabel}
      </Button>
    </div>
  );
}

export function JumpToLatest({ tid, onClick, className }: { tid: string; onClick: () => void; className?: string }) {
  return (
    <button
      type="button"
      onClick={onClick}
      className={cx("absolute left-1/2 z-10 inline-flex h-7 -translate-x-1/2 items-center gap-1.5 rounded-full border border-line-strong bg-surface px-3 text-[12px] font-medium text-fg shadow-pop hover:bg-hover", className)}
      data-testid={`${tid}-jump`}
    >
      <ArrowDown className="h-3 w-3" /> Latest
    </button>
  );
}

type ComposerProps = {
  tid: string;
  text: string;
  onChange: (text: string) => void;
  onSubmit: () => void;
  onStop: () => void;
  thinking: boolean;
  sending: boolean;
  /** Nothing can be sent at all (no agent). */
  disabled: boolean;
  placeholder: string;
  inputRef?: RefObject<HTMLTextAreaElement | null>;
  /** Rendered inside the box, above the text (the graph chat's context chips). */
  above?: ReactNode;
};

/** The message box: grows with its content, Enter sends, Shift+Enter breaks the line, Stop while the agent works. */
export function ChatComposer({ tid, text, onChange, onSubmit, onStop, thinking, sending, disabled, placeholder, inputRef, above }: ComposerProps) {
  const own = useRef<HTMLTextAreaElement>(null);
  const input = inputRef ?? own;

  // Grow with the content, up to a few lines.
  useLayoutEffect(() => {
    const el = input.current;
    if (!el) return;
    el.style.height = "auto";
    el.style.height = `${Math.min(el.scrollHeight, 132)}px`;
  }, [text, input]);

  // Give the keyboard back to the composer when the agent has finished.
  const wasThinking = useRef(false);
  useEffect(() => {
    if (wasThinking.current && !thinking) input.current?.focus();
    wasThinking.current = thinking;
  }, [thinking, input]);

  return (
    <div className={cx("rounded-lg border bg-surface transition-colors focus-within:border-accent", thinking ? "border-line" : "border-line-strong")}>
      {above}
      <div className="flex items-end gap-2 py-1.5 pr-1.5 pl-3">
        <textarea
          ref={input}
          rows={1}
          value={text}
          onChange={(e) => onChange(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) {
              e.preventDefault();
              onSubmit();
            }
          }}
          disabled={thinking || disabled}
          placeholder={placeholder}
          aria-label="Your message"
          data-testid={`${tid}-input`}
          className="no-ring max-h-[132px] min-h-[24px] min-w-0 flex-1 resize-none self-center bg-transparent text-[14px] leading-[1.5] outline-none placeholder:text-faint disabled:opacity-60"
        />
        {thinking ? (
          <Button variant="danger" icon={<Square className="h-3 w-3" fill="currentColor" />} onClick={onStop} data-testid={`${tid}-stop`}>
            Stop
          </Button>
        ) : (
          <Button variant="primary" icon={sending ? <Spinner /> : <ArrowUp className="h-3.5 w-3.5" />} onClick={onSubmit} disabled={!text.trim() || sending || disabled} data-testid={`${tid}-send`}>
            Send
          </Button>
        )}
      </div>
    </div>
  );
}
