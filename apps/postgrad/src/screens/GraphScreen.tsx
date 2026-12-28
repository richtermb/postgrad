import { Camera, Maximize2, Minus, MousePointer2, Plus, Search, Sparkles, X } from "lucide-react";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import ForceGraph2D, { type ForceGraphMethods } from "react-force-graph-2d";
import { useWidth } from "../components/Chat";
import { GraphChat } from "../components/GraphChat";
import { KindIcon } from "../components/NotePanel";
import { ScreenRecordingBanner } from "../components/ScreenRecordingFix";
import { Button, IconButton, Kbd, cx } from "../components/ui";
import { api } from "../lib/api";
import {
  buildAdjacency,
  defaultFilters,
  filterGraph,
  filtersActive,
  labelOpacity,
  linkEndId,
  nodeRadius,
  nodeRings,
  tagCounts,
  toSimData,
  type GraphFilters,
  type SimData,
  type SimLink,
  type SimNode,
} from "../lib/graph";
import { contextNotes, pruneSelected, toggleSelected } from "../lib/curator";
import { plural } from "../lib/format";
import { useApp } from "../lib/store";
import { graphPalettes, type Theme } from "../lib/theme";
import { masteryFraction } from "../lib/tutor";
import type { SearchHit } from "../lib/types";

declare global {
  interface Window {
    /** Test hook: page coordinates of a graph node, so scripts can click on the canvas. */
    __postgradGraph?: { nodePos(id: string): { x: number; y: number } | null; nodeIds(): string[] };
  }
}

type Props = {
  selectedId: string | null;
  theme: Theme;
  onOpenNote: (id: string) => void;
  onCloseNote: () => void;
  onCapture: () => void;
  capturing: boolean;
  /** The graph chat: whether its panel is open, and which chat it shows (null = a new one). */
  chat: GraphChatState;
  onChat: (next: GraphChatState) => void;
};

export type GraphChatState = { open: boolean; id: string | null };

/** Below this width of the screen the chat is drawn over the graph instead of beside it. */
const CHAT_DOCK_MIN_WIDTH = 760;
const mac = typeof navigator !== "undefined" && /Mac|iPhone|iPad/.test(navigator.platform);
const CHAT_SHORTCUT = mac ? "⌘J" : "Ctrl+J";

type FG = ForceGraphMethods<SimNode, SimLink>;

const LABEL_FONT = `-apple-system, BlinkMacSystemFont, "Segoe UI", system-ui, sans-serif`;

export function GraphScreen({ selectedId, theme, onOpenNote, onCloseNote, onCapture, capturing, chat, onChat }: Props) {
  const { graph, status, settings } = useApp();
  const [filters, setFilters] = useState<GraphFilters>(defaultFilters);
  // The canvas keeps reporting the node under the pointer's last position on it, even after
  // the pointer has left for a toolbar or the note panel, so hover counts only while it is inside.
  const [rawHoverId, setHoverId] = useState<string | null>(null);
  const [pointerInside, setPointerInside] = useState(false);
  const hoverId = pointerInside ? rawHoverId : null;
  /** Nodes picked with shift-click, in the order they were picked. */
  const [picked, setPicked] = useState<readonly string[]>([]);
  /** The open note, if the user took it out of the chat's context. */
  const [dismissedOpen, setDismissedOpen] = useState<string | null>(null);
  /** True once the first layout has come to rest. Later changes to the graph only nudge it. */
  const [settled, setSettled] = useState(false);
  const root = useRef<HTMLDivElement>(null);
  const rootWidth = useWidth(root);
  const [size, setSize] = useState<{ w: number; h: number } | null>(null);
  const wrap = useRef<HTMLDivElement>(null);
  const fg = useRef<FG | undefined>(undefined);
  const known = useRef(new Map<string, SimNode>());
  const fitted = useRef(false);
  const lastFocus = useRef<string | null>(null);
  const palette = graphPalettes[theme];

  const filtered = useMemo(() => (graph ? filterGraph(graph, filters) : null), [graph, filters]);
  const data: SimData = useMemo(() => {
    if (!filtered) return { nodes: [], links: [] };
    const d = toSimData(filtered, known.current.size ? { nodes: [...known.current.values()], links: [] } : null);
    for (const n of d.nodes) known.current.set(n.id, n);
    // Notes that left the vault (merged, deleted) are forgotten; ones only filtered out keep their place.
    if (graph) {
      const alive = new Set(graph.nodes.map((n) => n.id));
      for (const id of known.current.keys()) if (!alive.has(id)) known.current.delete(id);
    }
    return d;
  }, [filtered, graph]);
  const adjacency = useMemo(() => buildAdjacency(filtered?.edges ?? []), [filtered]);
  const maxDegree = useMemo(() => data.nodes.reduce((m, n) => Math.max(m, n.degree), 0), [data]);
  const tags = useMemo(() => tagCounts(graph?.nodes ?? []), [graph]);
  const counts = useMemo(() => {
    const c = { concept: 0, source: 0, other: 0, due: 0, tutored: 0 };
    for (const n of graph?.nodes ?? []) {
      c[n.kind]++;
      if (n.dueCards > 0) c.due++;
      if (masteryFraction(n.mastery) !== null) c.tutored++;
    }
    return c;
  }, [graph]);

  // A selected note that was merged away or deleted is no longer selected.
  useEffect(() => {
    if (graph) setPicked((p) => pruneSelected(p, graph.nodes));
  }, [graph]);
  useEffect(() => setDismissedOpen(null), [selectedId]);

  const pickedSet = useMemo(() => new Set(picked), [picked]);
  const context = useMemo(() => contextNotes(selectedId, picked, graph?.nodes ?? [], dismissedOpen), [selectedId, picked, graph, dismissedOpen]);
  const removeContext = useCallback(
    (id: string) => {
      setPicked((p) => p.filter((x) => x !== id));
      if (id === selectedId) setDismissedOpen(id);
    },
    [selectedId],
  );

  const chatRef = useRef(chat);
  chatRef.current = chat;
  const toggleChat = useCallback(() => onChat({ ...chatRef.current, open: !chatRef.current.open }), [onChat]);
  const setChatId = useCallback((id: string | null) => onChat({ ...chatRef.current, id }), [onChat]);
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if ((e.metaKey || e.ctrlKey) && !e.shiftKey && !e.altKey && e.key.toLowerCase() === "j") {
        e.preventDefault();
        toggleChat();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [toggleChat]);
  const chatOverlay = rootWidth !== null && rootWidth < CHAT_DOCK_MIN_WIDTH;

  // Track the container size; the canvas needs explicit pixel dimensions.
  useEffect(() => {
    const el = wrap.current;
    if (!el) return;
    const ro = new ResizeObserver(() => setSize({ w: el.clientWidth, h: el.clientHeight }));
    ro.observe(el);
    setSize({ w: el.clientWidth, h: el.clientHeight });
    return () => ro.disconnect();
  }, []);

  const hasGraph = data.nodes.length > 0 && size !== null;

  // Tune the simulation once the graph component exists.
  useEffect(() => {
    const g = fg.current;
    if (!g || !hasGraph) return;
    const charge = g.d3Force("charge") as { strength?: (v: number) => unknown; distanceMax?: (v: number) => unknown } | undefined;
    charge?.strength?.(-240);
    charge?.distanceMax?.(380);
    const link = g.d3Force("link") as { distance?: (v: number) => unknown } | undefined;
    link?.distance?.(52);
    g.d3ReheatSimulation();
  }, [hasGraph]);

  const focusNode = useCallback((id: string, ms = 500) => {
    const g = fg.current;
    const n = known.current.get(id);
    if (!g || !n || n.x === undefined || n.y === undefined) return false;
    g.centerAt(n.x, n.y, ms);
    if (g.zoom() < 2.2) g.zoom(2.2, ms);
    return true;
  }, []);

  const fit = useCallback((ms = 400) => fg.current?.zoomToFit(ms, 70), []);

  // Re-centre on the selected note whenever it changes (node click, wikilink, backlink, search).
  useEffect(() => {
    if (!hasGraph) return;
    if (!selectedId) {
      lastFocus.current = null;
      return;
    }
    if (lastFocus.current === selectedId) return;
    const visible = data.nodes.some((n) => n.id === selectedId);
    if (!visible) return;
    // Wait a frame so the canvas has its new width when the note panel has just opened.
    const t = window.setTimeout(() => {
      if (focusNode(selectedId)) {
        lastFocus.current = selectedId;
        fitted.current = true;
      }
    }, 60);
    return () => window.clearTimeout(t);
  }, [selectedId, hasGraph, data, focusNode]);

  // First layout: fit everything in view (unless we are already focused on a note).
  useEffect(() => {
    if (!hasGraph || fitted.current || selectedId) return;
    const t = window.setTimeout(() => {
      if (!fitted.current) {
        fit(0);
        fitted.current = true;
      }
    }, 120);
    return () => window.clearTimeout(t);
  }, [hasGraph, selectedId, fit]);

  useEffect(() => {
    window.__postgradGraph = {
      nodePos(id) {
        const n = known.current.get(id);
        const g = fg.current;
        const el = wrap.current;
        if (!n || !g || !el || n.x === undefined || n.y === undefined) return null;
        const p = g.graph2ScreenCoords(n.x, n.y);
        const r = el.getBoundingClientRect();
        return { x: r.left + p.x, y: r.top + p.y };
      },
      nodeIds: () => data.nodes.map((n) => n.id),
    };
    return () => {
      delete window.__postgradGraph;
    };
  }, [data]);

  const focusSet = useMemo(() => {
    if (!hoverId) return null;
    const s = new Set(adjacency.get(hoverId) ?? []);
    s.add(hoverId);
    return s;
  }, [hoverId, adjacency]);

  const paintNode = useCallback(
    (n: SimNode, ctx: CanvasRenderingContext2D, scale: number) => {
      if (n.x === undefined || n.y === undefined) return;
      const rings = nodeRings(n, scale, n.id === selectedId);
      const dim = focusSet !== null && !focusSet.has(n.id);
      ctx.globalAlpha = dim ? 0.16 : 1;
      ctx.beginPath();
      ctx.arc(n.x, n.y, rings.r, 0, Math.PI * 2);
      ctx.fillStyle = palette[n.kind];
      ctx.fill();
      const mastery = masteryFraction(n.mastery);
      if (rings.mastery !== null && mastery !== null) {
        // A faint full ring, with an arc from 12 o'clock proportional to mastery / 5.
        ctx.lineWidth = Math.max(1.1, 2 / scale);
        ctx.beginPath();
        ctx.arc(n.x, n.y, rings.mastery, 0, Math.PI * 2);
        ctx.strokeStyle = palette.masteryTrack;
        ctx.stroke();
        if (mastery > 0) {
          ctx.beginPath();
          ctx.arc(n.x, n.y, rings.mastery, -Math.PI / 2, -Math.PI / 2 + mastery * Math.PI * 2);
          ctx.lineCap = mastery < 1 ? "round" : "butt";
          ctx.strokeStyle = palette.mastery;
          ctx.stroke();
          ctx.lineCap = "butt";
        }
      }
      if (rings.due !== null) {
        ctx.beginPath();
        ctx.arc(n.x, n.y, rings.due, 0, Math.PI * 2);
        ctx.lineWidth = Math.max(0.6, 1.1 / scale);
        ctx.strokeStyle = palette.due;
        ctx.stroke();
      }
      if (pickedSet.has(n.id)) {
        // Shift-clicked for the graph chat: a soft disc and a solid ring, outside every other ring.
        const at = rings.outer + Math.max(2.2, 3.2 / scale);
        ctx.globalAlpha = 1;
        ctx.beginPath();
        ctx.arc(n.x, n.y, at, 0, Math.PI * 2);
        ctx.fillStyle = palette.pickedSoft;
        ctx.fill();
        ctx.lineWidth = Math.max(1, 2 / scale);
        ctx.strokeStyle = palette.picked;
        ctx.stroke();
      }
      if (rings.selection !== null) {
        ctx.globalAlpha = 1;
        ctx.beginPath();
        ctx.arc(n.x, n.y, rings.selection, 0, Math.PI * 2);
        ctx.lineWidth = Math.max(0.8, 1.5 / scale);
        ctx.strokeStyle = palette.selected;
        ctx.stroke();
      }
      ctx.globalAlpha = 1;
    },
    [focusSet, palette, selectedId, pickedSet],
  );

  const paintPointer = useCallback((n: SimNode, color: string, ctx: CanvasRenderingContext2D) => {
    if (n.x === undefined || n.y === undefined) return;
    ctx.fillStyle = color;
    ctx.beginPath();
    ctx.arc(n.x, n.y, nodeRadius(n.degree) + 3, 0, Math.PI * 2);
    ctx.fill();
  }, []);

  // Labels are drawn after all nodes so that no node covers another node's label.
  const paintLabels = useCallback(
    (ctx: CanvasRenderingContext2D, scale: number) => {
      const px = 11.5 / scale;
      ctx.font = `500 ${px}px ${LABEL_FONT}`;
      ctx.textAlign = "center";
      ctx.textBaseline = "top";
      ctx.lineJoin = "round";
      ctx.lineWidth = 3.2 / scale;
      ctx.strokeStyle = palette.halo;
      ctx.fillStyle = palette.label;
      // Most important first: hovered, selected, highlighted neighbours, then hubs. A label is
      // skipped when it would collide with one already placed, so text never overlaps.
      const rank = (n: SimNode) => (n.id === hoverId ? 4e6 : n.id === selectedId || pickedSet.has(n.id) ? 3e6 : focusSet?.has(n.id) ? 2e6 : 0) + n.degree;
      const ordered = [...data.nodes].sort((a, b) => rank(b) - rank(a));
      const placed: [number, number, number, number][] = [];
      const pad = 2 / scale;
      // Nodes are obstacles too: a label may sit under its own node but not on top of another.
      for (const n of data.nodes) {
        if (n.x === undefined || n.y === undefined) continue;
        const r = nodeRadius(n.degree);
        placed.push([n.x - r, n.y - r, n.x + r, n.y + r]);
      }
      for (const n of ordered) {
        if (n.x === undefined || n.y === undefined) continue;
        const isPicked = pickedSet.has(n.id);
        const forced = n.id === hoverId || n.id === selectedId || isPicked;
        let alpha: number;
        if (focusSet) alpha = focusSet.has(n.id) || isPicked ? 1 : 0;
        else if (forced) alpha = 1;
        else alpha = labelOpacity(scale, n.degree, maxDegree);
        if (alpha < 0.04) continue;
        const text = n.title.length > 34 ? n.title.slice(0, 33).trimEnd() + "…" : n.title;
        const y = n.y + nodeRings(n, scale, n.id === selectedId).outer + (isPicked ? Math.max(2.2, 3.2 / scale) : 0) + 3 / Math.max(1, scale) + 1.5 / scale;
        const half = ctx.measureText(text).width / 2 + pad;
        const box: [number, number, number, number] = [n.x - half, y - pad, n.x + half, y + px * 1.15 + pad];
        if (!forced && placed.some((b) => box[0] < b[2] && box[2] > b[0] && box[1] < b[3] && box[3] > b[1])) continue;
        placed.push(box);
        ctx.globalAlpha = alpha;
        ctx.strokeText(text, n.x, y);
        ctx.fillText(text, n.x, y);
      }
      ctx.globalAlpha = 1;
    },
    [data, focusSet, hoverId, maxDegree, palette, selectedId, pickedSet],
  );

  const linkColor = useCallback(
    (l: SimLink) => {
      if (!hoverId) return palette.link;
      return linkEndId(l.source) === hoverId || linkEndId(l.target) === hoverId ? palette.linkActive : palette.link.replace(/[\d.]+\)$/, "0.06)");
    },
    [hoverId, palette],
  );
  const linkWidth = useCallback((l: SimLink) => (hoverId && (linkEndId(l.source) === hoverId || linkEndId(l.target) === hoverId) ? 1.6 : 1), [hoverId]);

  const zoomBy = (f: number) => {
    const g = fg.current;
    if (g) g.zoom(Math.max(0.25, Math.min(8, g.zoom() * f)), 200);
  };

  const empty = graph !== null && graph.nodes.length === 0;
  const noMatch = graph !== null && graph.nodes.length > 0 && data.nodes.length === 0;
  const hovered = hoverId ? known.current.get(hoverId) : null;

  return (
    <div ref={root} className="flex h-full min-w-0 flex-1 flex-col bg-bg" data-testid="graph-screen">
      <ScreenRecordingBanner />
      <div className="relative flex min-h-0 flex-1">
      {chat.open && (
        <GraphChat
          chatId={chat.id}
          onChatId={setChatId}
          onClose={toggleChat}
          context={context}
          onRemoveContext={removeContext}
          onOpenNote={onOpenNote}
          overlay={chatOverlay}
          shortcut={CHAT_SHORTCUT}
        />
      )}
      <div className="relative min-h-0 min-w-0 flex-1 overflow-hidden" data-testid="graph-area">
      <div ref={wrap} className={cx("absolute inset-0", hoverId && "cursor-pointer")} data-testid="graph-canvas" onMouseEnter={() => setPointerInside(true)} onMouseMove={() => !pointerInside && setPointerInside(true)} onMouseLeave={() => setPointerInside(false)}>
        {hasGraph && size && (
          <ForceGraph2D<SimNode, SimLink>
            ref={fg}
            width={size.w}
            height={size.h}
            graphData={data}
            backgroundColor="rgba(0,0,0,0)"
            nodeLabel={() => ""}
            nodeCanvasObject={paintNode}
            nodePointerAreaPaint={paintPointer}
            onRenderFramePost={paintLabels}
            linkColor={linkColor}
            linkWidth={linkWidth}
            onNodeHover={(n) => setHoverId(n ? n.id : null)}
            onNodeClick={(n, e) => (e.shiftKey ? setPicked((p) => toggleSelected(p, n.id)) : onOpenNote(n.id))}
            onBackgroundClick={() => selectedId && onCloseNote()}
            // The first layout runs to rest. After that a change to the vault (a merge, a delete, a
            // new note) must not re-shuffle a graph the user has found their way around: the
            // simulation cools quickly, so only the neighbourhood of the change moves.
            onEngineStop={() => setSettled(true)}
            warmupTicks={settled ? 0 : 120}
            cooldownTime={settled ? 1800 : 6000}
            d3AlphaDecay={settled ? 0.16 : 0.028}
            d3VelocityDecay={0.32}
            minZoom={0.25}
            maxZoom={8}
          />
        )}
      </div>

      {!empty && graph && (
        <>
          <div className="pointer-events-none absolute inset-x-3 top-3 flex flex-wrap items-start gap-2">
            <button
              type="button"
              onClick={toggleChat}
              aria-pressed={chat.open}
              title={`Ask the agent to merge, delete, retitle or link notes (${CHAT_SHORTCUT})`}
              data-testid="graph-chat-toggle"
              className={cx(
                "pointer-events-auto flex h-8 shrink-0 items-center gap-1.5 rounded-lg border px-2.5 text-[13px] font-medium shadow-[0_1px_2px_rgb(0_0_0/0.08)] transition-colors",
                chat.open ? "border-accent bg-accent-soft text-accent" : "border-line bg-surface text-fg hover:bg-hover",
              )}
            >
              <Sparkles className="h-3.5 w-3.5 text-accent" aria-hidden="true" />
              Graph chat
              <Kbd>{CHAT_SHORTCUT}</Kbd>
            </button>
            <GraphSearch onPick={onOpenNote} />
            <div className="pointer-events-auto flex h-8 items-center gap-0.5 rounded-lg border border-line bg-surface px-1 shadow-[0_1px_2px_rgb(0_0_0/0.08)]" role="group" aria-label="Filters">
              <FilterToggle
                active={filters.kinds.concept}
                onClick={() => setFilters((f) => ({ ...f, kinds: { ...f.kinds, concept: !f.kinds.concept } }))}
                dot={palette.concept}
                label="Concepts"
                count={counts.concept}
              />
              {/* Only vaults from before provenance moved onto the notes have "source" notes. */}
              {counts.source > 0 && (
                <FilterToggle
                  active={filters.kinds.source}
                  onClick={() => setFilters((f) => ({ ...f, kinds: { ...f.kinds, source: !f.kinds.source } }))}
                  dot={palette.source}
                  label="Sources"
                  count={counts.source}
                />
              )}
              {counts.other > 0 && (
                <FilterToggle
                  active={filters.kinds.other}
                  onClick={() => setFilters((f) => ({ ...f, kinds: { ...f.kinds, other: !f.kinds.other } }))}
                  dot={palette.other}
                  label="Other"
                  count={counts.other}
                />
              )}
              <span className="mx-1 h-4 w-px bg-line" />
              <FilterToggle active={filters.dueOnly} onClick={() => setFilters((f) => ({ ...f, dueOnly: !f.dueOnly }))} ring={palette.due} label="Due" count={counts.due} pressedStyle />
              <span className="mx-1 h-4 w-px bg-line" />
              <select
                aria-label="Filter by tag"
                data-testid="tag-filter"
                value={filters.tag ?? ""}
                onChange={(e) => setFilters((f) => ({ ...f, tag: e.target.value || null }))}
                className={cx("h-6 max-w-[9.5rem] rounded-md bg-transparent px-1.5 text-[12px] hover:bg-hover", filters.tag ? "font-medium text-accent" : "text-muted")}
              >
                <option value="">All tags</option>
                {tags.map((t) => (
                  <option key={t.tag} value={t.tag}>
                    #{t.tag} ({t.count})
                  </option>
                ))}
              </select>
              {filtersActive(filters) && (
                <IconButton label="Clear filters" className="h-6 w-6" onClick={() => setFilters(defaultFilters)}>
                  <X className="h-3.5 w-3.5" />
                </IconButton>
              )}
            </div>
            {picked.length > 0 && (
              <div className="pointer-events-auto flex h-8 items-center gap-1 rounded-lg border bg-surface pr-1 pl-2.5 text-[12px] shadow-[0_1px_2px_rgb(0_0_0/0.08)]" style={{ borderColor: palette.picked }} data-testid="selection-bar">
                <span className="h-2 w-2 shrink-0 rounded-full" style={{ boxShadow: `inset 0 0 0 1.5px ${palette.picked}`, background: palette.pickedSoft }} aria-hidden="true" />
                <span className="font-medium text-fg tabular-nums">{plural(picked.length, "note")} selected</span>
                {!chat.open && (
                  <button type="button" onClick={toggleChat} className="ml-1 h-6 rounded-md px-1.5 font-medium text-accent hover:bg-accent-soft" data-testid="selection-ask">
                    Ask the agent
                  </button>
                )}
                <IconButton label="Clear selection" className="h-6 w-6" onClick={() => setPicked([])} data-testid="selection-clear">
                  <X className="h-3.5 w-3.5" />
                </IconButton>
              </div>
            )}
          </div>

          <div className="pointer-events-none absolute bottom-3 left-3 flex max-w-[calc(100%-9rem)] items-center gap-3 truncate rounded-md bg-bg/80 px-2 py-1 text-[11.5px] text-muted">
            {hovered ? (
              <span className="flex min-w-0 items-center gap-1.5 text-fg">
                <KindIcon kind={hovered.kind} className="h-3 w-3" />
                <span className="truncate font-medium">{hovered.title}</span>
                <span className="shrink-0 text-muted">
                  · {plural(hovered.degree, "link")}
                  {hovered.cardCount > 0 && ` · ${plural(hovered.cardCount, "card")}`}
                  {hovered.dueCards > 0 && ` · ${hovered.dueCards} due`}
                  {masteryFraction(hovered.mastery) !== null && ` · mastery ${hovered.mastery}/5`}
                </span>
              </span>
            ) : (
              <span data-testid="graph-summary" title="Click a note to open it. Shift-click notes to select several for the graph chat.">
                {plural(data.nodes.length, "note")} · {plural(data.links.length, "link")}
                {filtersActive(filters) && ` (of ${graph.nodes.length})`}
              </span>
            )}
            {!hovered && counts.tutored > 0 && (
              <span className="flex shrink-0 items-center gap-1.5" data-testid="mastery-legend" title="The arc around a note shows the highest level a tutor session recorded for it, out of 5">
                <svg viewBox="0 0 14 14" className="h-3.5 w-3.5" aria-hidden="true">
                  <circle cx="7" cy="7" r="5" fill="none" stroke={palette.masteryTrack} strokeWidth="2" />
                  <path d="M7 2 A5 5 0 1 1 2 7" fill="none" stroke={palette.mastery} strokeWidth="2" strokeLinecap="round" />
                </svg>
                tutor mastery
              </span>
            )}
          </div>

          <div className="absolute right-3 bottom-3 flex items-center rounded-lg border border-line bg-surface p-0.5">
            <IconButton label="Zoom out" onClick={() => zoomBy(1 / 1.4)}>
              <Minus className="h-3.5 w-3.5" />
            </IconButton>
            <IconButton label="Zoom in" onClick={() => zoomBy(1.4)}>
              <Plus className="h-3.5 w-3.5" />
            </IconButton>
            <IconButton label="Fit graph to view" onClick={() => fit()} data-testid="graph-fit">
              <Maximize2 className="h-3.5 w-3.5" />
            </IconButton>
          </div>
        </>
      )}

      {noMatch && (
        <div className="absolute inset-0 flex items-center justify-center">
          <div className="text-center">
            <p className="font-medium text-fg">No notes match these filters</p>
            <Button className="mt-3" onClick={() => setFilters(defaultFilters)}>
              Clear filters
            </Button>
          </div>
        </div>
      )}

      {empty && (
        <div className="absolute inset-0 flex items-center justify-center overflow-y-auto p-6" data-testid="graph-empty">
          <div className="w-full max-w-[460px]">
            <h1 className="text-[20px] font-semibold tracking-[-0.01em]">Nothing learned yet</h1>
            <p className="mt-2 text-[14px] leading-relaxed text-muted">
              postgrad turns what you read into linked notes and flashcards. It never records in the background — it captures only when you ask.
            </p>
            <ol className="mt-5 flex flex-col gap-3 text-[13.5px] leading-snug">
              <Step n={1} title="Open something worth remembering">
                A Wikipedia article, a paper, a PDF.
              </Step>
              <Step n={2} title={`Shake the mouse for about ${plural(settings?.shakeSeconds ?? 2, "second")}`}>
                A ring fills as you shake. When it completes, a screenshot of what you are reading lands in the inbox.
              </Step>
              <Step n={3} title="Your agent writes the notes">
                {status?.activeAgent ? `${status.activeAgent === "claude" ? "Claude Code" : "Codex"} reads the capture, writes thorough notes into your vault and links them here.` : "Claude Code or Codex reads the capture, writes thorough notes into your vault and links them here."}
              </Step>
            </ol>
            <div className="mt-6 flex flex-wrap items-center gap-3">
              <Button variant="primary" icon={<Camera className="h-3.5 w-3.5" />} onClick={onCapture} disabled={capturing} data-testid="empty-capture">
                Capture now
              </Button>
              <span className="flex items-center gap-1.5 text-[12px] text-faint">
                <MousePointer2 className="h-3.5 w-3.5" /> or shake the mouse over what you are reading
              </span>
            </div>
            {status && !status.activeAgent && (
              <p className="mt-5 rounded-md bg-warn-soft px-3 py-2 text-[12.5px] text-warn">No agent CLI was found. Captures will wait in the inbox until Claude Code or Codex is installed.</p>
            )}
          </div>
        </div>
      )}
      </div>
      </div>
    </div>
  );
}

function Step({ n, title, children }: { n: number; title: string; children: React.ReactNode }) {
  return (
    <li className="flex gap-3">
      <span className="mt-px flex h-5 w-5 shrink-0 items-center justify-center rounded-full border border-line-strong text-[11px] font-semibold text-muted">{n}</span>
      <span>
        <span className="font-medium text-fg">{title}</span>
        <span className="mt-0.5 block text-muted">{children}</span>
      </span>
    </li>
  );
}

function FilterToggle({
  active,
  onClick,
  label,
  count,
  dot,
  ring,
  pressedStyle,
}: {
  active: boolean;
  onClick: () => void;
  label: string;
  count: number;
  dot?: string;
  ring?: string;
  pressedStyle?: boolean;
}) {
  return (
    <button
      type="button"
      aria-pressed={active}
      onClick={onClick}
      data-filter={label.toLowerCase()}
      className={cx(
        "flex h-6 items-center gap-1.5 rounded-md px-1.5 text-[12px] transition-colors hover:bg-hover",
        pressedStyle ? (active ? "bg-accent-soft font-medium text-accent" : "text-muted") : active ? "text-fg" : "text-faint line-through decoration-line-strong",
      )}
    >
      <span
        className="h-2 w-2 shrink-0 rounded-full"
        style={dot ? { background: dot, opacity: active ? 1 : 0.35 } : { boxShadow: `inset 0 0 0 1.5px ${ring}` }}
        aria-hidden="true"
      />
      {label}
      <span className="text-faint tabular-nums no-underline">{count}</span>
    </button>
  );
}

function GraphSearch({ onPick }: { onPick: (id: string) => void }) {
  const [query, setQuery] = useState("");
  const [hits, setHits] = useState<SearchHit[] | null>(null);
  const [active, setActive] = useState(0);
  const [open, setOpen] = useState(false);
  const input = useRef<HTMLInputElement>(null);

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
        .then((h) => {
          if (!cancelled) {
            setHits(h);
            setActive(0);
          }
        })
        .catch(() => {
          if (!cancelled) setHits([]);
        });
    }, 120);
    return () => {
      cancelled = true;
      window.clearTimeout(t);
    };
  }, [query]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const typing = e.target instanceof HTMLElement && /^(INPUT|TEXTAREA|SELECT)$/.test(e.target.tagName);
      if ((e.key === "/" && !typing) || ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "k")) {
        e.preventDefault();
        input.current?.focus();
        input.current?.select();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  const pick = (h: SearchHit) => {
    onPick(h.id);
    setOpen(false);
    setQuery("");
    input.current?.blur();
  };

  return (
    <div className="pointer-events-auto relative w-[min(300px,100%)]">
      <div className="flex h-8 items-center gap-2 rounded-lg border border-line bg-surface px-2.5 shadow-[0_1px_2px_rgb(0_0_0/0.08)] focus-within:border-accent">
        <Search className="h-3.5 w-3.5 shrink-0 text-faint" aria-hidden="true" />
        <input
          ref={input}
          value={query}
          onChange={(e) => {
            setQuery(e.target.value);
            setOpen(true);
          }}
          onFocus={() => setOpen(true)}
          onBlur={() => window.setTimeout(() => setOpen(false), 120)}
          onKeyDown={(e) => {
            if (e.key === "Escape") {
              e.stopPropagation();
              setQuery("");
              input.current?.blur();
            } else if (e.key === "ArrowDown" && hits?.length) {
              e.preventDefault();
              setActive((a) => (a + 1) % hits.length);
            } else if (e.key === "ArrowUp" && hits?.length) {
              e.preventDefault();
              setActive((a) => (a - 1 + hits.length) % hits.length);
            } else if (e.key === "Enter") {
              const h = hits?.[active];
              if (h) pick(h);
            }
          }}
          placeholder="Search notes"
          aria-label="Search notes"
          role="combobox"
          aria-expanded={open && hits !== null}
          aria-controls="graph-search-results"
          data-testid="graph-search"
          className="no-ring min-w-0 flex-1 bg-transparent text-[13px] outline-none placeholder:text-faint"
        />
        {!query && <Kbd>/</Kbd>}
      </div>
      {open && hits !== null && (
        <ul id="graph-search-results" role="listbox" className="absolute inset-x-0 top-9 z-20 max-h-[min(380px,60vh)] overflow-y-auto rounded-lg border border-line-strong bg-surface p-1 shadow-pop">
          {hits.length === 0 ? (
            <li className="px-2.5 py-2 text-muted">No notes found</li>
          ) : (
            hits.map((h, i) => (
              <li key={h.id} role="option" aria-selected={i === active}>
                <button
                  type="button"
                  data-hit={h.id}
                  onMouseDown={(e) => e.preventDefault()}
                  onMouseEnter={() => setActive(i)}
                  onClick={() => pick(h)}
                  className={cx("flex w-full flex-col rounded-md px-2.5 py-1.5 text-left", i === active && "bg-hover")}
                >
                  <span className="flex min-w-0 items-center gap-1.5">
                    <KindIcon kind={h.kind} className="h-3 w-3" />
                    <span className="truncate font-medium text-fg">{h.title}</span>
                  </span>
                  <span className="mt-0.5 line-clamp-1 text-[12px] text-muted">{h.snippet}</span>
                </button>
              </li>
            ))
          )}
        </ul>
      )}
    </div>
  );
}
