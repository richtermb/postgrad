import type { Graph, GraphEdge, GraphNode, NoteKind } from "./types";

export type GraphFilters = {
  kinds: Record<NoteKind, boolean>;
  tag: string | null;
  dueOnly: boolean;
};

export const defaultFilters: GraphFilters = {
  kinds: { concept: true, source: true, other: true },
  tag: null,
  dueOnly: false,
};

export function filtersActive(f: GraphFilters): boolean {
  return !f.kinds.concept || !f.kinds.source || !f.kinds.other || f.tag !== null || f.dueOnly;
}

export function nodeMatches(n: GraphNode, f: GraphFilters): boolean {
  if (!f.kinds[n.kind]) return false;
  if (f.tag !== null && !n.tags.includes(f.tag)) return false;
  if (f.dueOnly && n.dueCards <= 0) return false;
  return true;
}

/** Keep matching nodes and only the edges whose both ends survive. Drops dangling/self edges. */
export function filterGraph(graph: Graph, f: GraphFilters): Graph {
  const nodes = graph.nodes.filter((n) => nodeMatches(n, f));
  const keep = new Set(nodes.map((n) => n.id));
  const seen = new Set<string>();
  const edges: GraphEdge[] = [];
  for (const e of graph.edges) {
    if (e.source === e.target || !keep.has(e.source) || !keep.has(e.target)) continue;
    const key = e.source < e.target ? `${e.source}\u0000${e.target}` : `${e.target}\u0000${e.source}`;
    if (seen.has(key)) continue;
    seen.add(key);
    edges.push(e);
  }
  return { nodes, edges };
}

export function buildAdjacency(edges: readonly GraphEdge[]): Map<string, Set<string>> {
  const adj = new Map<string, Set<string>>();
  const add = (a: string, b: string) => {
    let s = adj.get(a);
    if (!s) adj.set(a, (s = new Set()));
    s.add(b);
  };
  for (const e of edges) {
    add(e.source, e.target);
    add(e.target, e.source);
  }
  return adj;
}

/** Tags ordered by how many notes carry them (then alphabetically). */
export function tagCounts(nodes: readonly GraphNode[]): { tag: string; count: number }[] {
  const m = new Map<string, number>();
  for (const n of nodes) for (const t of n.tags) m.set(t, (m.get(t) ?? 0) + 1);
  return [...m.entries()]
    .map(([tag, count]) => ({ tag, count }))
    .sort((a, b) => b.count - a.count || a.tag.localeCompare(b.tag));
}

/** Node radius in graph units: grows with the square root of degree so hubs don't dominate. */
export function nodeRadius(degree: number): number {
  return 2.6 + Math.sqrt(Math.max(0, degree)) * 1.25;
}

/**
 * Radii of the rings drawn around a node, in graph units, at a given zoom. From the inside out:
 * the tutor-mastery arc, the due-cards ring, the selection ring. Each is pushed outward only
 * by the rings that are actually present, and `outer` is where the label may start.
 */
export function nodeRings(n: Pick<GraphNode, "degree" | "dueCards" | "mastery">, scale: number, selected: boolean) {
  const r = nodeRadius(n.degree);
  const step = Math.max(1.7, 2.9 / scale);
  let at = r;
  const mastery = n.mastery !== null && n.mastery !== undefined ? (at += step) : null;
  const due = n.dueCards > 0 ? (at += step) : null;
  const selection = selected ? (at += Math.max(2, 2.8 / scale)) : null;
  return { r, mastery, due, selection, outer: at };
}

/**
 * Label opacity as a function of zoom. Hubs get their labels first; leaves fade in as you
 * zoom further, like Obsidian's graph view.
 */
export function labelOpacity(zoom: number, degree: number, maxDegree: number): number {
  const importance = maxDegree > 0 ? Math.sqrt(degree / maxDegree) : 0; // 0..1
  const start = 1.5 - importance * 1.2; // zoom at which the label starts to appear
  const t = (zoom - start) / 0.55;
  return Math.max(0, Math.min(1, t));
}

export type SimNode = GraphNode & { x?: number; y?: number; vx?: number; vy?: number; fx?: number; fy?: number };
export type SimLink = { source: string | SimNode; target: string | SimNode };
export type SimData = { nodes: SimNode[]; links: SimLink[] };

/**
 * Shape a Graph for the force simulation while reusing the previous node objects, so that a
 * refetch (after `vault:changed` or a graded card) keeps every existing node where it is.
 * New nodes are seeded next to an already-placed neighbour rather than at the origin.
 */
export function toSimData(graph: Graph, prev: SimData | null): SimData {
  const old = new Map<string, SimNode>();
  if (prev) for (const n of prev.nodes) old.set(n.id, n);
  const nodes: SimNode[] = graph.nodes.map((n) => {
    const existing = old.get(n.id);
    return existing ? Object.assign(existing, n) : { ...n };
  });
  const byId = new Map(nodes.map((n) => [n.id, n]));
  if (prev) {
    const adj = buildAdjacency(graph.edges);
    for (const n of nodes) {
      if (n.x !== undefined) continue;
      for (const nb of adj.get(n.id) ?? []) {
        const p = byId.get(nb);
        if (p && p.x !== undefined && p.y !== undefined) {
          const a = hashAngle(n.id);
          n.x = p.x + Math.cos(a) * 18;
          n.y = p.y + Math.sin(a) * 18;
          break;
        }
      }
    }
  }
  const links: SimLink[] = graph.edges
    .filter((e) => byId.has(e.source) && byId.has(e.target))
    .map((e) => ({ source: e.source, target: e.target }));
  return { nodes, links };
}

function hashAngle(s: string): number {
  let h = 2166136261;
  for (let i = 0; i < s.length; i++) h = Math.imul(h ^ s.charCodeAt(i), 16777619);
  return ((h >>> 0) / 4294967296) * Math.PI * 2;
}

export function linkEndId(end: string | SimNode): string {
  return typeof end === "string" ? end : end.id;
}
