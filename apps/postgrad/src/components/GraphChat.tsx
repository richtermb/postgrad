import { ChevronDown, MessagesSquare, Plus, Sparkles, Trash2, X } from "lucide-react";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { api } from "../lib/api";
import { CURATOR_TITLE, curatorExamples, sessionsOfKind } from "../lib/curator";
import { relativeTime } from "../lib/format";
import { useApp } from "../lib/store";
import { needsRetry, retryText } from "../lib/tutor";
import { useTutor } from "../lib/tutorStore";
import type { NoteRef } from "../lib/types";
import { agentName } from "../screens/InboxScreen";
import { ChatComposer, ChatMessages, ChatRetry, JumpToLatest, useChatThread, useStickToBottom } from "./Chat";
import { KindIcon } from "./NotePanel";
import { IconButton, Kbd, Spinner, cx } from "./ui";

type Props = {
  /** The chat shown, or null for a new one that does not exist until its first message is sent. */
  chatId: string | null;
  onChatId: (id: string | null) => void;
  onClose: () => void;
  /** The notes sent along with each message: the open note and the selected nodes. */
  context: readonly NoteRef[];
  onRemoveContext: (id: string) => void;
  onOpenNote: (id: string) => void;
  /** Drawn over the graph (narrow windows) rather than docked beside it. */
  overlay: boolean;
  /** Label of the keyboard shortcut that toggles the panel. */
  shortcut: string;
};

/**
 * The graph chat: ask the agent to reorganise the vault — merge, delete, retitle, link, split —
 * from beside the graph. A "curator" session on the backend; one conversation at a time.
 */
export function GraphChat({ chatId, onChatId, onClose, context, onRemoveContext, onOpenNote, overlay, shortcut }: Props) {
  const { graph, status, startTutor, sendTutor, deleteTutor, attempt } = useApp();
  const all = useTutor((s) => s.sessions);
  const chats = useMemo(() => sessionsOfKind(all, "curator"), [all]);
  const session = chats.find((s) => s.id === chatId) ?? null;
  const { loaded, loadError, raw, messages, thinking, streaming, activity } = useChatThread(session ? session.id : null, session);
  const [text, setText] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [sending, setSending] = useState(false);
  const [menu, setMenu] = useState(false);
  const [confirmDelete, setConfirmDelete] = useState<string | null>(null);
  const input = useRef<HTMLTextAreaElement>(null);
  const { scroller, onScroll, atBottom, toBottom } = useStickToBottom([messages, streaming, thinking, activity, loaded, session?.status, chatId, error]);

  const noAgent = status !== null && status.activeAgent === null;
  const links: NoteRef[] = useMemo(() => (graph?.nodes ?? []).map((n) => ({ id: n.id, title: n.title })), [graph]);
  const kinds = useMemo(() => new Map((graph?.nodes ?? []).map((n) => [n.id, n.kind])), [graph]);
  const contextIds = useMemo(() => context.map((n) => n.id), [context]);
  const examples = useMemo(() => curatorExamples(context), [context]);

  // A chat that was deleted elsewhere (or never existed) falls back to a new one.
  const listed = useTutor((s) => s.listed);
  useEffect(() => {
    if (chatId && listed && !session) onChatId(null);
  }, [chatId, listed, session, onChatId]);

  useEffect(() => {
    input.current?.focus();
  }, [chatId]);

  const send = useCallback(
    async (body: string): Promise<boolean> => {
      const t = body.trim();
      if (!t || thinking || sending || noAgent) return false;
      setSending(true);
      setError(null);
      toBottom();
      let id = session?.id ?? null;
      if (!id) {
        // The chat is created by its first message.
        const created = await startTutor({ kind: "curator", topic: null, noteIds: [], targetLevel: null }, setError);
        if (!created) {
          setSending(false);
          return false;
        }
        id = created.id;
        onChatId(id);
      }
      const res = await sendTutor(id, t, contextIds, true);
      // A rejected message (the agent is busy with the inbox, say) is reported here and the text is kept.
      if (!res.ok) setError(res.error);
      setSending(false);
      return res.ok;
    },
    [thinking, sending, noAgent, session, startTutor, sendTutor, contextIds, onChatId, toBottom],
  );

  const submit = async () => {
    const body = text;
    if (!body.trim()) return;
    setText("");
    if (!(await send(body))) setText(body);
  };

  const stop = () => session && void attempt("Could not stop the agent", () => api.tutorCancel(session.id));

  const pick = (id: string | null) => {
    setMenu(false);
    setError(null);
    setConfirmDelete(null);
    onChatId(id);
  };

  const remove = async (id: string) => {
    if (confirmDelete !== id) {
      setConfirmDelete(id);
      return;
    }
    setConfirmDelete(null);
    if ((await deleteTutor(id)) && id === chatId) onChatId(null);
  };

  const fillExample = (t: string) => {
    setText(t);
    const el = input.current;
    if (!el) return;
    el.focus();
    // After React has put the text in: caret at the end, where the request is completed.
    window.setTimeout(() => el.setSelectionRange(t.length, t.length), 0);
  };

  const busy = thinking || sending;
  const retry = session ? needsRetry(session, raw, loaded) : false;
  const title = session?.title ?? "New chat";
  const blank = messages.length === 0 && !thinking && !retry && !(session && !loaded);
  const agent = session?.agent ?? status?.activeAgent ?? null;

  return (
    <aside
      aria-label="Graph chat"
      data-testid="graph-chat"
      data-overlay={overlay}
      data-session-id={session?.id ?? ""}
      data-status={session?.status ?? "new"}
      className={cx("z-30 flex h-full min-h-0 flex-col border-r bg-surface", overlay ? "animate-fade absolute inset-y-0 left-0 w-[min(360px,100%)] border-line-strong shadow-pop" : "relative w-[360px] shrink-0 border-line")}
    >
      <header className="relative flex h-11 shrink-0 items-center gap-1 border-b border-line pr-1.5 pl-2">
        <button
          type="button"
          onClick={() => setMenu((m) => !m)}
          aria-haspopup="menu"
          aria-expanded={menu}
          data-testid="chat-menu"
          title="Switch chat"
          className="flex h-7 min-w-0 flex-1 items-center gap-1.5 rounded-md px-1.5 text-left hover:bg-hover"
        >
          <Sparkles className="h-3.5 w-3.5 shrink-0 text-accent" aria-hidden="true" />
          <span className="min-w-0 truncate text-[13px] font-semibold" data-testid="chat-title">
            {title === CURATOR_TITLE ? "New chat" : title}
          </span>
          <ChevronDown className="h-3.5 w-3.5 shrink-0 text-faint" aria-hidden="true" />
        </button>
        <IconButton label="New chat" onClick={() => pick(null)} disabled={!session} data-testid="chat-new">
          <Plus className="h-4 w-4" />
        </IconButton>
        <IconButton label={`Close chat (${shortcut})`} onClick={onClose} data-testid="chat-close">
          <X className="h-4 w-4" />
        </IconButton>

        {menu && (
          <>
            <div className="fixed inset-0 z-10" onClick={() => setMenu(false)} aria-hidden="true" />
            <div role="menu" data-testid="chat-list" className="animate-fade absolute top-10 right-1.5 left-1.5 z-20 max-h-[min(360px,60vh)] overflow-y-auto rounded-lg border border-line-strong bg-surface p-1 shadow-pop">
              <button type="button" role="menuitem" onClick={() => pick(null)} data-chat="new" className={cx("flex h-8 w-full items-center gap-2 rounded-md px-2 text-left text-[13px] font-medium hover:bg-hover", !session && "bg-raised")}>
                <Plus className="h-3.5 w-3.5 text-muted" /> New chat
              </button>
              {chats.length > 0 && <div className="mx-2 mt-1.5 mb-1 text-[11px] font-semibold tracking-[0.06em] text-faint uppercase">Earlier chats</div>}
              {chats.map((c) => (
                <div key={c.id} className={cx("group flex items-center rounded-md hover:bg-hover", c.id === session?.id && "bg-raised")} data-chat={c.id}>
                  <button type="button" role="menuitem" onClick={() => pick(c.id)} className="flex min-w-0 flex-1 items-center gap-2 py-1.5 pr-1 pl-2 text-left">
                    {c.status === "thinking" ? <Spinner className="h-3 w-3 shrink-0 text-accent" /> : <MessagesSquare className="h-3.5 w-3.5 shrink-0 text-faint" aria-hidden="true" />}
                    <span className="min-w-0 flex-1 truncate text-[13px] text-fg" title={c.title}>
                      {c.title}
                    </span>
                    <span className="shrink-0 text-[11.5px] text-faint tabular-nums">{relativeTime(c.updatedAt)}</span>
                  </button>
                  {confirmDelete === c.id ? (
                    <button type="button" onClick={() => void remove(c.id)} data-chat-delete-confirm={c.id} className="mr-1 h-6 shrink-0 rounded-md bg-danger-soft px-2 text-[12px] font-medium text-danger">
                      Delete?
                    </button>
                  ) : (
                    <IconButton label={`Delete chat “${c.title}”`} onClick={() => void remove(c.id)} disabled={c.status === "thinking"} data-chat-delete={c.id} className="mr-0.5 h-6 w-6 hover:text-danger">
                      <Trash2 className="h-3.5 w-3.5" />
                    </IconButton>
                  )}
                </div>
              ))}
            </div>
          </>
        )}
      </header>

      <div className="relative flex min-h-0 flex-1 flex-col">
        {blank ? (
          // Not the conversation's scroller: the introduction is read from the top.
          <div className="flex min-h-0 flex-1 flex-col gap-4 overflow-y-auto px-4 pt-5 pb-4" data-testid="chat-empty">
            <div>
              <h2 className="text-[15px] font-semibold tracking-[-0.01em]">Manage your graph by asking</h2>
              <p className="mt-1.5 text-[13px] leading-relaxed text-muted">
                {agent ? agentName(agent) : "Your agent"} edits the notes in your vault for you: it can merge duplicates, delete, retitle, split and link notes, and fix the links that pointed at them. The graph updates when it is done.
              </p>
            </div>
            <div className="flex flex-col gap-1.5" role="group" aria-label="Example requests">
              <span className="text-[11px] font-semibold tracking-[0.06em] text-faint uppercase">Try asking</span>
              {examples.map((ex) => (
                <button
                  key={ex.label}
                  type="button"
                  onClick={() => fillExample(ex.text)}
                  disabled={noAgent}
                  data-example={ex.label}
                  className="rounded-lg border border-line bg-bg px-3 py-2 text-left text-[13px] leading-snug text-fg transition-colors hover:border-accent hover:bg-accent-soft disabled:pointer-events-none disabled:opacity-50"
                >
                  {ex.label}
                </button>
              ))}
            </div>
            <p className="text-[12px] leading-relaxed text-faint">
              Open a note, or shift-click several in the graph, and they go along as context — “this note”, “these two”. Deleted and merged notes are moved to <code className="font-mono text-[11.5px]">.trash/</code> in your vault, never erased.
            </p>
            {noAgent && <p className="rounded-md bg-warn-soft px-3 py-2 text-[12.5px] leading-relaxed text-warn" data-testid="chat-no-agent">No agent CLI was found. The graph chat needs Claude Code or Codex installed on this Mac.</p>}
          </div>
        ) : (
          <div ref={scroller} onScroll={onScroll} className="min-h-0 flex-1 overflow-y-auto" data-testid="chat-scroll">
          <div className="flex flex-col gap-4 px-4 pt-4 pb-4">
            {session && !loaded && !loadError && messages.length === 0 && (
              <span className="flex items-center gap-2 text-muted">
                <Spinner /> Loading the conversation…
              </span>
            )}
            {loadError && <p className="rounded-md bg-danger-soft px-3 py-2 text-[12.5px] break-words text-danger">The conversation could not be loaded: {loadError}</p>}
            <ChatMessages tid="chat" messages={messages} links={links} onOpenNote={onOpenNote} thinking={thinking} streaming={streaming} thinkingLabel={`${agent ? agentName(agent) : "The agent"} is working…`} activity={activity} />
            {retry && session && (
              <ChatRetry
                tid="chat"
                failed={session.status === "failed"}
                error={session.error}
                failedTitle="The agent could not finish"
                stoppedText="The request was stopped."
                retryLabel="Retry"
                resumeLabel="Ask again"
                onRetry={() => void send(retryText(raw))}
                disabled={busy || noAgent}
              />
            )}
          </div>
          </div>
        )}
        {!atBottom && !blank && <JumpToLatest tid="chat" onClick={toBottom} className="bottom-3" />}
      </div>

      <div className="shrink-0 border-t border-line bg-surface px-3 pt-2.5 pb-2.5">
        {error && (
          <div className="mb-2 flex items-start gap-2 rounded-md bg-danger-soft py-2 pr-1.5 pl-3 text-[12.5px] leading-relaxed text-danger" role="alert" data-testid="chat-send-error">
            <span className="min-w-0 flex-1 break-words">{error}</span>
            <button type="button" aria-label="Dismiss" onClick={() => setError(null)} className="shrink-0 rounded p-0.5 hover:bg-hover">
              <X className="h-3.5 w-3.5" />
            </button>
          </div>
        )}
        <ChatComposer
          tid="chat"
          text={text}
          onChange={setText}
          onSubmit={() => void submit()}
          onStop={stop}
          thinking={thinking}
          sending={sending}
          disabled={noAgent}
          inputRef={input}
          placeholder={noAgent ? "Install Claude Code or Codex to continue" : thinking ? "The agent is working…" : "Ask for a change to your notes…"}
          above={
            <div className="flex min-h-8 flex-wrap items-center gap-1 border-b border-line px-2 py-1" data-testid="chat-context" aria-label="Notes sent as context">
              {context.length === 0 ? (
                <span className="px-1 text-[11.5px] text-faint">No notes in context. Open one, or shift-click nodes.</span>
              ) : (
                <>
                  <span className="px-1 text-[11.5px] text-faint">Context</span>
                  {context.map((n) => (
                    <span key={n.id} data-context={n.id} className="inline-flex h-5.5 max-w-full items-center gap-1 rounded-md border border-line bg-raised pr-0.5 pl-1.5 text-[12px] text-fg">
                      <KindIcon kind={kinds.get(n.id) ?? "concept"} className="h-3 w-3" />
                      <button type="button" onClick={() => onOpenNote(n.id)} className="max-w-[11rem] truncate hover:underline" title={`Open ${n.title}`}>
                        {n.title}
                      </button>
                      <button type="button" aria-label={`Remove ${n.title} from the context`} onClick={() => onRemoveContext(n.id)} className="rounded p-0.5 text-faint hover:bg-hover hover:text-fg">
                        <X className="h-3 w-3" />
                      </button>
                    </span>
                  ))}
                </>
              )}
            </div>
          }
        />
        <p className="mt-1.5 flex items-center gap-1.5 text-[11.5px] text-faint">
          Enter to send <span aria-hidden="true">·</span> <Kbd>{shortcut}</Kbd> closes
        </p>
      </div>
    </aside>
  );
}
