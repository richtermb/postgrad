import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { AgentRun } from "../types";
import { resolveWikilink, tokenizeWikilinks } from "../wikilinks";
import { createMockBackend } from "./backend";
import { seedNotes } from "./vault";

describe("mock backend", () => {
  beforeEach(() => vi.useFakeTimers({ now: new Date(2026, 11, 27, 15, 0, 0) }));
  afterEach(() => vi.useRealTimers());

  const make = (scenario?: "default" | "empty" | "no-agent" | "no-permission") => createMockBackend({ scenario, speed: 0 });

  it("serves a connected sample vault of the expected size", async () => {
    const api = make();
    const g = await api.getGraph();
    expect(g.nodes.length).toBe(seedNotes.length);
    expect(g.nodes.length).toBeGreaterThanOrEqual(40);
    expect(g.nodes.length).toBeLessThanOrEqual(60);
    const ids = new Set(g.nodes.map((n) => n.id));
    for (const e of g.edges) {
      expect(ids.has(e.source) && ids.has(e.target)).toBe(true);
      expect(e.source).not.toBe(e.target);
    }
    // No orphans, and degrees agree with the edge list.
    for (const n of g.nodes) {
      expect(n.degree).toBe(g.edges.filter((e) => e.source === n.id || e.target === n.id).length);
      expect(n.degree).toBeGreaterThan(0);
    }
    const stats = await api.getReviewStats();
    expect(stats.totalCards).toBeGreaterThanOrEqual(70);
    expect(stats.dueNow).toBeGreaterThan(0);
    expect(stats.newAvailable).toBe(10);
    expect(g.nodes.reduce((s, n) => s + n.dueCards, 0)).toBe(stats.dueNow);
  });

  it("returns notes whose wikilinks resolve through `links`, with matching backlinks", async () => {
    const api = make();
    const note = await api.getNote("concepts/entropy");
    expect(note.markdown.startsWith("# Entropy")).toBe(true);
    const targets = tokenizeWikilinks(note.markdown).flatMap((t) => (t.type === "wikilink" ? [t.target] : []));
    const unresolved = targets.filter((t) => !resolveWikilink(t, note.links));
    expect(unresolved).toEqual(["Ergodic hypothesis"]);
    // New vaults have no "source" notes: where a note came from is on the note itself.
    expect(note.backlinks.some((b) => b.id.startsWith("sources/"))).toBe(false);
    expect(note.sources).toEqual([{ title: "Entropy — Wikipedia", url: "https://en.wikipedia.org/wiki/Entropy", capture: null }]);
    const other = await api.getNote("concepts/landauers-principle");
    expect(other.links.map((l) => l.id)).toContain("concepts/entropy");
    expect(note.backlinks.map((b) => b.id)).toContain("concepts/landauers-principle");
    await expect(api.getNote("nope")).rejects.toThrow(/not found/i);
  });

  it("grading a card reschedules it and updates stats and the graph", async () => {
    const api = make();
    const before = await api.getReviewStats();
    const queue = await api.listDueCards(500);
    expect(queue.length).toBe(before.dueNow + before.newAvailable);
    const first = queue[0]!;
    expect(first.state).not.toBe("new");
    const graded = await api.gradeCard(first.id, 3);
    expect(graded.reps).toBe(first.reps + 1);
    expect(Date.parse(graded.due!)).toBeGreaterThan(Date.now());
    const after = await api.getReviewStats();
    expect(after.dueNow).toBe(before.dueNow - 1);
    expect(after.reviewedToday).toBe(1);
    expect(after.streakDays).toBe(before.streakDays + 1);
    expect((await api.listDueCards(500)).some((c) => c.id === first.id)).toBe(false);
    expect((await api.getNote(first.noteId)).cards.find((c) => c.id === first.id)?.due).toBe(graded.due);

    const fresh = queue.find((c) => c.state === "new")!;
    await api.gradeCard(fresh.id, 4);
    expect((await api.getReviewStats()).newAvailable).toBe(before.newAvailable - 1);
    await expect(api.gradeCard("missing", 3)).rejects.toThrow();
  });

  it("searches titles before body text", async () => {
    const api = make();
    const hits = await api.searchNotes("entropy");
    expect(hits[0]?.id).toBe("concepts/entropy");
    expect(hits.length).toBeGreaterThan(3);
    expect(await api.searchNotes("   ")).toEqual([]);
    expect(await api.searchNotes("zzzzqqq")).toEqual([]);
  });

  it("processing the inbox streams a log, updates captures and adds notes to the graph", async () => {
    const api = createMockBackend({ speed: 0.01 });
    const runs: AgentRun[] = [];
    const lines: string[] = [];
    const captureStates: string[] = [];
    let vaultChanges = 0;
    api.on("agent:run", (r) => runs.push(r));
    api.on("agent:log", (l) => lines.push(l.line));
    api.on("capture:updated", (c) => captureStates.push(c.status));
    api.on("vault:changed", () => vaultChanges++);

    const nodesBefore = (await flush(api.getGraph())).nodes.length;
    const cardsBefore = (await flush(api.getReviewStats())).totalCards;
    const started = api.processInbox();
    await vi.advanceTimersByTimeAsync(1);
    const run = await started;
    expect(run.status).toBe("running");
    expect(run.captureIds).toHaveLength(3);
    const second = expect(api.processInbox()).rejects.toThrow(/already in progress/);
    await vi.advanceTimersByTimeAsync(1);
    await second;
    await vi.runAllTimersAsync();

    expect(runs.map((r) => r.status)).toEqual(["running", "succeeded"]);
    expect(runs.at(-1)?.summary).toMatch(/Kolmogorov complexity/);
    expect(lines.length).toBeGreaterThan(8);
    expect(await flush(api.getAgentLog(run.id))).toBe(lines.join("\n"));
    expect(captureStates.filter((s) => s === "processing")).toHaveLength(3);
    expect(captureStates.filter((s) => s === "processed")).toHaveLength(3);
    expect(vaultChanges).toBeGreaterThan(0);

    const g = await flush(api.getGraph());
    expect(g.nodes.length).toBe(nodesBefore + 3); // one note per capture, and no "source" notes
    expect(g.nodes.some((n) => n.kind === "source")).toBe(false);
    const added = g.nodes.find((n) => n.id === "concepts/kolmogorov-complexity");
    expect(added?.degree).toBeGreaterThanOrEqual(3);
    expect((await flush(api.getReviewStats())).totalCards).toBe(cardsBefore + 6);
    expect((await flush(api.listCaptures())).filter((c) => c.status === "pending")).toHaveLength(0);
    const none = expect(api.processInbox()).rejects.toThrow(/nothing to process/i);
    await vi.runAllTimersAsync();
    await none;
    expect((await flush(api.listAgentRuns()))[0]?.id).toBe(run.id);
  });

  it("can cancel a run, returning captures to pending", async () => {
    const api = createMockBackend({ speed: 1 });
    const statuses: string[] = [];
    api.on("agent:run", (r) => statuses.push(r.status));
    const p = api.processInbox();
    await vi.advanceTimersByTimeAsync(700);
    await p;
    const c = api.cancelAgentRun();
    await vi.runAllTimersAsync();
    await c;
    expect(statuses).toEqual(["running", "cancelled"]);
    expect((await flush(api.listCaptures())).filter((x) => x.status === "pending")).toHaveLength(3);
  });

  it("capture, retry and delete behave like the real inbox", async () => {
    const api = make();
    const created: string[] = [];
    api.on("capture:created", (c) => created.push(c.id));
    const cap = await api.captureNow();
    expect(cap.status).toBe("pending");
    expect(created).toEqual([cap.id]);
    expect((await api.listCaptures())[0]?.id).toBe(cap.id);
    expect(api.screenshotSrc(cap)).toMatch(/^data:image\/svg\+xml/);

    const failed = (await api.listCaptures()).find((c) => c.status === "failed")!;
    expect(failed.error).toBeTruthy();
    const retried = await api.retryCapture(failed.id);
    expect(retried).toMatchObject({ status: "pending", error: null });
    await api.deleteCapture(cap.id);
    expect((await api.listCaptures()).some((c) => c.id === cap.id)).toBe(false);
    await expect(api.deleteCapture(cap.id)).rejects.toThrow();
  });

  it("scenarios: empty vault, no agent, no permission", async () => {
    const empty = make("empty");
    expect((await empty.getGraph()).nodes).toEqual([]);
    expect(await empty.getReviewStats()).toEqual({ dueNow: 0, newAvailable: 0, reviewedToday: 0, totalCards: 0, streakDays: 0 });
    expect(await empty.listDueCards(10)).toEqual([]);

    const noAgent = make("no-agent");
    expect((await noAgent.getStatus()).activeAgent).toBeNull();
    await expect(noAgent.processInbox()).rejects.toThrow(/No agent CLI/);

    const noPerm = make("no-permission");
    expect((await noPerm.getStatus()).listening).toBe(false);
    // The grant flow (request → restart → granted) is covered in tutor.test.ts.
    expect((await noPerm.getStatus()).permissions.screenRecording).toBe(false);
  });

  it("settings are validated and drive the active agent", async () => {
    const api = make();
    const s = await api.getSettings();
    const saved = await api.setSettings({ ...s, agent: "codex", shakeSeconds: 99, newCardsPerDay: 3.6 });
    expect(saved).toMatchObject({ agent: "codex", shakeSeconds: 10, newCardsPerDay: 4 });
    expect((await api.getStatus()).activeAgent).toBe("codex");
    expect((await api.getReviewStats()).newAvailable).toBe(4);
    await api.setSettings({ ...saved, shakeEnabled: false });
    expect((await api.getStatus()).listening).toBe(false);
  });
});

async function flush<T>(p: Promise<T>): Promise<T> {
  await vi.runAllTimersAsync();
  return p;
}
