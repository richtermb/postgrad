import { describe, expect, it } from "vitest";
import { buildAdjacency, defaultFilters, filterGraph, filtersActive, labelOpacity, nodeRadius, tagCounts, toSimData } from "./graph";
import type { Graph, GraphNode } from "./types";

const node = (id: string, over: Partial<GraphNode> = {}): GraphNode => ({
  id,
  title: id,
  kind: "concept",
  tags: [],
  cardCount: 0,
  dueCards: 0,
  degree: 1,
  mastery: null,
  ...over,
});

const graph: Graph = {
  nodes: [node("a", { tags: ["physics"], dueCards: 2 }), node("b", { tags: ["physics", "bio"] }), node("c", { kind: "source", tags: ["bio"] }), node("d", { kind: "other" })],
  edges: [
    { source: "a", target: "b" },
    { source: "b", target: "a" }, // duplicate, reversed
    { source: "b", target: "c" },
    { source: "c", target: "c" }, // self loop
    { source: "c", target: "zzz" }, // dangling
  ],
};

describe("filterGraph", () => {
  it("with default filters keeps all nodes and cleans edges", () => {
    const g = filterGraph(graph, defaultFilters);
    expect(g.nodes.map((n) => n.id)).toEqual(["a", "b", "c", "d"]);
    expect(g.edges).toEqual([
      { source: "a", target: "b" },
      { source: "b", target: "c" },
    ]);
    expect(filtersActive(defaultFilters)).toBe(false);
  });

  it("filters by kind and drops edges to removed nodes", () => {
    const g = filterGraph(graph, { ...defaultFilters, kinds: { concept: true, source: false, other: true } });
    expect(g.nodes.map((n) => n.id)).toEqual(["a", "b", "d"]);
    expect(g.edges).toEqual([{ source: "a", target: "b" }]);
  });

  it("filters by tag and by due cards", () => {
    expect(filterGraph(graph, { ...defaultFilters, tag: "bio" }).nodes.map((n) => n.id)).toEqual(["b", "c"]);
    const due = filterGraph(graph, { ...defaultFilters, dueOnly: true });
    expect(due.nodes.map((n) => n.id)).toEqual(["a"]);
    expect(due.edges).toEqual([]);
    expect(filtersActive({ ...defaultFilters, dueOnly: true })).toBe(true);
  });
});

describe("graph helpers", () => {
  it("builds a symmetric adjacency map", () => {
    const adj = buildAdjacency(filterGraph(graph, defaultFilters).edges);
    expect([...(adj.get("b") ?? [])].sort()).toEqual(["a", "c"]);
    expect([...(adj.get("a") ?? [])]).toEqual(["b"]);
    expect(adj.get("d")).toBeUndefined();
  });

  it("counts tags, most used first", () => {
    expect(tagCounts(graph.nodes)).toEqual([
      { tag: "bio", count: 2 },
      { tag: "physics", count: 2 },
    ]);
  });

  it("sizes nodes monotonically and shows hub labels first", () => {
    expect(nodeRadius(0)).toBeGreaterThan(0);
    expect(nodeRadius(16)).toBeGreaterThan(nodeRadius(4));
    expect(nodeRadius(-3)).toBe(nodeRadius(0));
    expect(labelOpacity(0.8, 10, 10)).toBeGreaterThan(labelOpacity(0.8, 1, 10));
    expect(labelOpacity(0.2, 1, 10)).toBe(0);
    expect(labelOpacity(5, 1, 10)).toBe(1);
    expect(labelOpacity(1, 0, 0)).toBe(0);
  });
});

describe("toSimData", () => {
  it("reuses node objects so positions survive a refetch", () => {
    const first = toSimData(filterGraph(graph, defaultFilters), null);
    const a = first.nodes.find((n) => n.id === "a")!;
    a.x = 10;
    a.y = 20;
    const updated: Graph = { nodes: graph.nodes.map((n) => (n.id === "a" ? { ...n, dueCards: 0 } : n)), edges: graph.edges };
    const second = toSimData(filterGraph(updated, defaultFilters), first);
    const a2 = second.nodes.find((n) => n.id === "a")!;
    expect(a2).toBe(a);
    expect(a2.x).toBe(10);
    expect(a2.dueCards).toBe(0);
  });

  it("seeds a new node next to a placed neighbour and emits id-based links", () => {
    const first = toSimData(filterGraph(graph, defaultFilters), null);
    first.nodes.forEach((n, i) => {
      n.x = 100 + i;
      n.y = 200;
    });
    const grown: Graph = { nodes: [...graph.nodes, node("e")], edges: [...graph.edges, { source: "e", target: "a" }] };
    const second = toSimData(filterGraph(grown, defaultFilters), first);
    const e = second.nodes.find((n) => n.id === "e")!;
    expect(Math.hypot((e.x ?? 0) - 100, (e.y ?? 0) - 200)).toBeCloseTo(18, 5);
    expect(second.links).toContainEqual({ source: "e", target: "a" });
    expect(second.links.every((l) => typeof l.source === "string")).toBe(true);
  });
});
