import type {
  AgentKind,
  AgentRun,
  Backend,
  Capture,
  Card,
  EventMap,
  EventName,
  Graph,
  GraphNode,
  Note,
  NoteRef,
  Rating,
  SearchHit,
  Settings,
  Status,
} from "../types";
import { linkKey, noteBody, tokenizeWikilinks } from "../wikilinks";
import { computeStats, dueQueue, isDue, schedule, startOfDay, type ReviewLogEntry } from "./scheduler";
import { incomingNotes, seedNotes, type IncomingNote, type SeedNote } from "./vault";

/**
 * In-memory stand-in for the Tauri backend, used whenever the UI runs in a plain browser.
 * It keeps real state (captures, cards, runs, notes) and emits the same events the Rust side
 * does, so every screen behaves as it will in the app.
 */

export type MockScenario = "default" | "empty" | "no-agent" | "no-permission";

export type MockOptions = {
  scenario?: MockScenario;
  /** Multiplier for simulated latencies and agent pacing. 0 makes everything immediate. */
  speed?: number;
  now?: () => number;
};

export type MockBackend = Backend & {
  /** Test/demo hook: emit any backend event by hand (e.g. shake progress). */
  emit<E extends EventName>(event: E, payload: EventMap[E]): void;
};

const MIN = 60_000;
const HOUR = 60 * MIN;
const DAY = 24 * HOUR;
const VAULT = "/Users/you/postgrad";

type StoredNote = SeedNote & { createdAt: number };

export function createMockBackend(opts: MockOptions = {}): MockBackend {
  const scenario = opts.scenario ?? "default";
  const speed = opts.speed ?? 1;
  const now = opts.now ?? (() => Date.now());
  const iso = (t: number) => new Date(t).toISOString();
  const t0 = now();

  // ── events ────────────────────────────────────────────────────────────────────────────
  const listeners = new Map<EventName, Set<(p: never) => void>>();
  function emit<E extends EventName>(event: E, payload: EventMap[E]) {
    for (const fn of [...(listeners.get(event) ?? [])]) (fn as (p: EventMap[E]) => void)(payload);
  }
  const delay = <T>(value: T, ms = 60): Promise<T> =>
    speed === 0 ? Promise.resolve(value) : new Promise((r) => setTimeout(() => r(value), ms * speed));
  const sleep = (ms: number) => (speed === 0 ? Promise.resolve() : new Promise<void>((r) => setTimeout(r, ms * speed)));
  const clone = <T>(v: T): T => structuredClone(v);

  // ── state ─────────────────────────────────────────────────────────────────────────────
  let settings: Settings = {
    vaultPath: VAULT,
    agent: "auto",
    agentWebAccess: true,
    shakeEnabled: true,
    shakeSensitivity: "medium",
    shakeSeconds: 2,
    autoProcess: false,
    newCardsPerDay: 10,
  };
  const permissions = {
    screenRecording: scenario !== "no-permission",
    accessibility: scenario === "default" || scenario === "empty" ? true : false,
  };
  const agents: { claude: string | null; codex: string | null } =
    scenario === "no-agent"
      ? { claude: null, codex: null }
      : { claude: "/Users/you/.local/bin/claude", codex: "/opt/homebrew/bin/codex" };

  const notes = new Map<string, StoredNote>();
  const cards: Card[] = [];
  const captures: Capture[] = [];
  const runs: AgentRun[] = [];
  const logs = new Map<string, string[]>();
  const reviewLog: ReviewLogEntry[] = [];
  const pastReviewDays = new Set<number>();
  const incomingPool: IncomingNote[] = [...incomingNotes];
  let seq = 0;
  const nextId = (prefix: string) => `${prefix}_${(t0 + ++seq).toString(36)}`;

  function addNote(seed: SeedNote, createdAt: number, cardState: (i: number) => Partial<Card>) {
    notes.set(seed.id, { ...seed, createdAt });
    seed.cards.forEach(([question, answer], i) => {
      cards.push({
        id: `${seed.id}#${i + 1}`,
        noteId: seed.id,
        noteTitle: seed.title,
        question,
        answer,
        due: null,
        state: "new",
        reps: 0,
        lapses: 0,
        intervalDays: 0,
        ...cardState(i),
      });
    });
  }

  if (scenario !== "empty") seedDefault();

  function seedDefault() {
    // A deterministic spread of card states: some new, some due, most scheduled ahead.
    let n = 0;
    for (const seed of seedNotes) {
      addNote(seed, t0 - 18 * DAY, () => {
        const k = n++ % 12;
        if (k === 0 || k === 7) return {}; // new
        if (k === 2 || k === 9) {
          const interval = [3, 8, 15][k % 3] ?? 3;
          return { state: "review", reps: 2 + (k % 4), intervalDays: interval, due: iso(t0 - (1 + k) * 3 * HOUR) };
        }
        if (k === 11 && n % 24 === 0) return { state: "learning", reps: 1, due: iso(t0 - 5 * MIN) };
        if (k === 4 && n % 5 === 0) return { state: "relearning", reps: 5, lapses: 1, intervalDays: 2, due: iso(t0 - 20 * MIN) };
        const interval = [2, 5, 9, 21, 34, 60][k % 6] ?? 5;
        return { state: "review", reps: 3 + (k % 5), lapses: k === 3 ? 1 : 0, intervalDays: interval, due: iso(t0 + ((k % 6) + 1) * 1.7 * DAY) };
      });
    }
    // Review history: a six-day streak up to yesterday, nothing yet today.
    for (let d = 1; d <= 6; d++) pastReviewDays.add(startOfDay(t0 - d * DAY));

    const cap = (
      ago: number,
      title: string,
      app: string,
      url: string | null,
      documentPath: string | null,
      chars: number,
      status: Capture["status"],
      error: string | null = null,
    ): Capture => {
      const id = nextId("cap");
      return {
        id,
        capturedAt: iso(t0 - ago),
        title,
        app,
        url,
        documentPath,
        screenshotPath: `${VAULT}/.postgrad/captures/${id}.png`,
        chars,
        status,
        error,
      };
    };
    captures.push(
      cap(4 * MIN, "Kolmogorov complexity — Wikipedia", "Safari", "https://en.wikipedia.org/wiki/Kolmogorov_complexity", null, 5210, "pending"),
      cap(11 * MIN, "Tetrarchy — Wikipedia", "Arc", "https://en.wikipedia.org/wiki/Tetrarchy", null, 4388, "pending"),
      cap(
        3 * HOUR,
        "statmech-lecture-07-partition-functions-and-the-canonical-ensemble-final-v2.pdf — page 12 of 48",
        "Preview",
        null,
        "/Users/you/Documents/courses/phys304/statmech-lecture-07-partition-functions-and-the-canonical-ensemble-final-v2.pdf",
        2904,
        "failed",
        "Agent exited with code 1: API rate limit reached before the note was written. Nothing was changed in the vault.",
      ),
      cap(2 * DAY, "The new frontier of genome engineering with CRISPR-Cas9", "Preview", null, "/Users/you/Downloads/doudna-charpentier-2014.pdf", 6120, "processed"),
      cap(4 * DAY, "Symbiogenesis — Wikipedia", "Safari", "https://en.wikipedia.org/wiki/Symbiogenesis", null, 4875, "processed"),
      cap(6 * DAY, "Central dogma of molecular biology — Wikipedia", "Safari", "https://en.wikipedia.org/wiki/Central_dogma_of_molecular_biology", null, 3991, "processed"),
      cap(9 * DAY, "Second Punic War — Wikipedia", "Arc", "https://en.wikipedia.org/wiki/Second_Punic_War", null, 5602, "processed"),
    );

    const run = (
      ago: number,
      secs: number,
      kind: AgentRun["kind"],
      status: AgentRun["status"],
      agent: AgentKind,
      captureIds: string[],
      summary: string | null,
      error: string | null,
      log: string[],
    ) => {
      const id = nextId("run");
      runs.push({ id, kind, startedAt: iso(t0 - ago), finishedAt: iso(t0 - ago + secs * 1000), status, agent, captureIds, summary, error });
      logs.set(id, log);
    };
    const [, , failed, crispr, symbio] = captures;
    run(
      3 * HOUR - 20_000,
      41,
      "ingest",
      "failed",
      "claude",
      failed ? [failed.id] : [],
      null,
      "Agent exited with code 1: API rate limit reached before the note was written.",
      [
        "$ claude -p --output-format stream-json (cwd: ~/postgrad)",
        "Reading capture: statmech-lecture-07 … page 12 of 48",
        "Looking at screenshot (2880×1800)",
        "Topic identified: canonical ensemble, partition function",
        "Searching vault for related notes…",
        "  found concepts/statistical-mechanics.md",
        "  found concepts/boltzmanns-entropy-formula.md",
        "error: 429 rate_limit_error — retry budget exhausted",
        "Agent exited with code 1",
      ],
    );
    run(
      2 * DAY - 30_000,
      96,
      "ingest",
      "succeeded",
      "claude",
      [crispr?.id, symbio?.id].filter((x): x is string => !!x),
      "Wrote 2 source notes and 6 concept notes (CRISPR, Virus, Endosymbiosis, Mitochondrion, ATP, Horizontal gene transfer); linked Enzyme and Protein folding. Added 13 flashcards.",
      null,
      [
        "$ claude -p --output-format stream-json (cwd: ~/postgrad)",
        "Reading 2 captures from inbox",
        "Looking at screenshot: “The new frontier of genome engineering with CRISPR-Cas9”",
        "Fetching the article for full context (web access on)",
        "Writing sources/crispr-review-pdf.md",
        "Writing concepts/crispr.md",
        "Writing concepts/virus.md",
        "Linking concepts/enzyme.md ↔ concepts/crispr.md",
        "Looking at screenshot: “Symbiogenesis — Wikipedia”",
        "Writing sources/symbiogenesis-wikipedia.md",
        "Writing concepts/endosymbiosis.md",
        "Updating concepts/mitochondrion.md (added section on bacterial origin)",
        "Writing concepts/horizontal-gene-transfer.md",
        "Writing 13 flashcards",
        "Done in 1m 36s",
      ],
    );
    run(
      5 * DAY,
      148,
      "reorganize",
      "succeeded",
      "codex",
      [],
      "Merged duplicate notes “Entropy (information theory)” into Shannon entropy, added 9 missing cross-links between the physics and biology clusters, and normalised tags.",
      null,
      [
        "$ codex exec --full-auto (cwd: ~/postgrad)",
        "Scanning 51 notes",
        "Duplicate found: concepts/entropy-information-theory.md ≈ concepts/shannon-entropy.md → merging",
        "Adding link ATP → Gibbs free energy",
        "Adding link Protein folding → Entropy",
        "Adding link Genetic code → Information theory",
        "Normalising tags: “info-theory” → “information-theory” (6 notes)",
        "Vault is consistent: 0 broken wikilinks",
        "Done in 2m 28s",
      ],
    );
    runs.sort((a, b) => Date.parse(b.startedAt) - Date.parse(a.startedAt));
  }

  // ── derived vault views ───────────────────────────────────────────────────────────────
  function titleIndex(): Map<string, StoredNote> {
    const idx = new Map<string, StoredNote>();
    for (const n of notes.values()) {
      idx.set(linkKey(n.title), n);
      idx.set(linkKey(n.id), n);
      idx.set(linkKey(n.id.split("/").pop() ?? n.id), n);
    }
    return idx;
  }

  function outgoing(n: StoredNote, idx: Map<string, StoredNote>): StoredNote[] {
    const seen = new Set<string>();
    const out: StoredNote[] = [];
    for (const tok of tokenizeWikilinks(n.body)) {
      if (tok.type !== "wikilink") continue;
      const hit = idx.get(linkKey(tok.target));
      if (hit && hit.id !== n.id && !seen.has(hit.id)) {
        seen.add(hit.id);
        out.push(hit);
      }
    }
    return out;
  }

  function buildGraph(): Graph {
    const idx = titleIndex();
    const t = now();
    const edges: Graph["edges"] = [];
    const seen = new Set<string>();
    const degree = new Map<string, number>();
    for (const n of notes.values()) {
      for (const target of outgoing(n, idx)) {
        const key = n.id < target.id ? `${n.id}|${target.id}` : `${target.id}|${n.id}`;
        if (seen.has(key)) continue;
        seen.add(key);
        edges.push({ source: n.id, target: target.id });
        degree.set(n.id, (degree.get(n.id) ?? 0) + 1);
        degree.set(target.id, (degree.get(target.id) ?? 0) + 1);
      }
    }
    const nodes: GraphNode[] = [...notes.values()].map((n) => {
      const own = cards.filter((c) => c.noteId === n.id);
      return {
        id: n.id,
        title: n.title,
        kind: n.kind,
        tags: n.tags,
        cardCount: own.length,
        dueCards: own.filter((c) => isDue(c, t)).length,
        degree: degree.get(n.id) ?? 0,
      };
    });
    return { nodes, edges };
  }

  function toMarkdown(n: StoredNote): string {
    return n.body.startsWith("# ") ? n.body : `# ${n.title}\n\n${n.body}`;
  }

  function buildNote(id: string): Note {
    const n = notes.get(id);
    if (!n) throw new Error(`Note not found: ${id}`);
    const idx = titleIndex();
    const ref = (x: StoredNote): NoteRef => ({ id: x.id, title: x.title });
    const backlinks = [...notes.values()].filter((o) => o.id !== id && outgoing(o, idx).some((x) => x.id === id));
    return {
      id: n.id,
      title: n.title,
      kind: n.kind,
      path: `${settings.vaultPath}/${n.id}.md`,
      markdown: toMarkdown(n),
      frontmatter: { title: n.title, tags: n.tags, created: iso(n.createdAt).slice(0, 10), ...(n.frontmatter ?? {}) },
      links: outgoing(n, idx).map(ref),
      backlinks: backlinks.map(ref).sort((a, b) => a.title.localeCompare(b.title)),
      cards: clone(cards.filter((c) => c.noteId === id)),
    };
  }

  function activeAgent(): AgentKind | null {
    if (settings.agent === "claude") return agents.claude ? "claude" : null;
    if (settings.agent === "codex") return agents.codex ? "codex" : null;
    return agents.claude ? "claude" : agents.codex ? "codex" : null;
  }

  function buildStatus(): Status {
    return {
      permissions: { ...permissions },
      agents: { ...agents },
      activeAgent: activeAgent(),
      listening: settings.shakeEnabled && permissions.screenRecording,
      vaultPath: settings.vaultPath,
    };
  }

  // ── simulated agent ───────────────────────────────────────────────────────────────────
  let cancelRequested = false;
  const runningRun = () => runs.find((r) => r.status === "running") ?? null;

  function log(run: AgentRun, line: string) {
    const arr = logs.get(run.id) ?? [];
    arr.push(line);
    logs.set(run.id, arr);
    emit("agent:log", { runId: run.id, line });
  }

  function updateCapture(c: Capture, patch: Partial<Capture>) {
    Object.assign(c, patch);
    emit("capture:updated", clone(c));
  }

  function finishRun(run: AgentRun, patch: Partial<AgentRun>) {
    Object.assign(run, { finishedAt: iso(now()) }, patch);
    emit("agent:run", clone(run));
  }

  function startRun(kind: AgentRun["kind"], captureIds: string[]): AgentRun {
    const agent = activeAgent();
    if (!agent) throw new Error("No agent CLI found. Install Claude Code or Codex to process captures.");
    if (runningRun()) throw new Error("An agent run is already in progress.");
    cancelRequested = false;
    const run: AgentRun = {
      id: nextId("run"),
      kind,
      startedAt: iso(now()),
      finishedAt: null,
      status: "running",
      agent,
      captureIds,
      summary: null,
      error: null,
    };
    runs.unshift(run);
    logs.set(run.id, []);
    emit("agent:run", clone(run));
    return run;
  }

  function takeIncoming(c: Capture): SeedNote {
    let i = incomingPool.findIndex((n) => n.match.test(c.title) && !notes.has(n.id));
    if (i === -1) i = incomingPool.findIndex((n) => !notes.has(n.id));
    if (i !== -1) {
      const [n] = incomingPool.splice(i, 1);
      if (n) return n;
    }
    // Nothing prepared for this capture: write a short stub that still links into the vault.
    const title = c.title.replace(/\s+[—–-]\s+Wikipedia$/, "").slice(0, 80) || "Untitled capture";
    const slug = linkKey(title) || c.id;
    const related = [...notes.values()].find((n) => n.kind === "concept");
    return {
      id: `concepts/${slug}`,
      title,
      kind: "concept",
      tags: ["unsorted"],
      body: `Notes written from a capture of “${c.title}” in ${c.app}.\n\nThis is placeholder content from the mock agent.${related ? ` Related: [[${related.title}]].` : ""}`,
      cards: [[`What was the capture “${title}” about?`, "This card was generated by the mock agent."]],
    };
  }

  async function ingest(run: AgentRun) {
    const todo = captures.filter((c) => run.captureIds.includes(c.id));
    const cmd = run.agent === "claude" ? "claude -p --output-format stream-json" : "codex exec --full-auto";
    const written: string[] = [];
    let newCards = 0;
    const cancelled = () => {
      if (!cancelRequested) return false;
      log(run, "Cancelled by user");
      for (const c of todo) if (c.status === "processing") updateCapture(c, { status: "pending" });
      finishRun(run, { status: "cancelled", summary: written.length ? `Cancelled after writing ${written.join(", ")}.` : null });
      if (written.length) emit("vault:changed", null);
      return true;
    };

    log(run, `$ ${cmd} (cwd: ${settings.vaultPath.replace(/^\/Users\/[^/]+/, "~")})`);
    await sleep(350);
    log(run, `Reading ${todo.length} capture${todo.length === 1 ? "" : "s"} from inbox`);
    for (const c of todo) {
      if (cancelled()) return;
      updateCapture(c, { status: "processing", error: null });
      await sleep(450);
      if (cancelled()) return;
      log(run, `Looking at screenshot: “${c.title}”`);
      await sleep(500);
      if (cancelled()) return;
      const note = takeIncoming(c);
      log(run, `Topic identified: ${note.title}`);
      await sleep(350);
      if (settings.agentWebAccess && c.url) {
        log(run, `Fetching ${new URL(c.url).host} for full context (web access on)`);
        await sleep(500);
        if (cancelled()) return;
      }
      log(run, "Searching vault for related notes…");
      const idx = titleIndex();
      const related = tokenizeWikilinks(note.body)
        .flatMap((tk) => (tk.type === "wikilink" ? [idx.get(linkKey(tk.target))] : []))
        .filter((n): n is StoredNote => !!n);
      for (const r of related.slice(0, 3)) log(run, `  found ${r.id}.md`);
      await sleep(500);
      if (cancelled()) return;

      const srcSlug = linkKey(c.title).slice(0, 60) || c.id;
      const src: SeedNote = {
        id: `sources/${srcSlug}`,
        title: c.title,
        kind: "source",
        tags: note.tags.slice(0, 2),
        frontmatter: { ...(c.url ? { url: c.url } : {}), ...(c.documentPath ? { document: c.documentPath } : {}), app: c.app, captured: c.capturedAt.slice(0, 10) },
        body: `Captured from ${c.app}${c.url ? ` (${new URL(c.url).host})` : ""}.\n\n**Notes written from this capture**\n\n- [[${note.title}]]`,
        cards: [],
      };
      log(run, `Writing ${src.id}.md`);
      addNote(src, now(), () => ({}));
      await sleep(300);
      log(run, `Writing ${note.id}.md`);
      addNote(note, now(), () => ({}));
      written.push(note.title);
      newCards += note.cards.length;
      // Give the new note a backlink from one existing neighbour, as a real agent would.
      const neighbour = related[0];
      if (neighbour && !neighbour.body.includes(`[[${note.title}]]`)) {
        neighbour.body += `\n\nSee also [[${note.title}]].`;
        log(run, `Linking ${neighbour.id}.md ↔ ${note.id}.md`);
      }
      await sleep(300);
      log(run, `Writing ${note.cards.length} flashcard${note.cards.length === 1 ? "" : "s"}`);
      updateCapture(c, { status: "processed", error: null });
      emit("vault:changed", null);
      await sleep(250);
    }
    if (cancelled()) return;
    log(run, "Done");
    finishRun(run, {
      status: "succeeded",
      summary: `Wrote ${written.length} concept note${written.length === 1 ? "" : "s"} (${written.join(", ")}) and ${todo.length} source note${todo.length === 1 ? "" : "s"}. Added ${newCards} flashcard${newCards === 1 ? "" : "s"}.`,
    });
    emit("vault:changed", null);
  }

  async function reorganizeRun(run: AgentRun) {
    const cmd = run.agent === "claude" ? "claude -p --output-format stream-json" : "codex exec --full-auto";
    const steps = [
      `$ ${cmd} (cwd: ~/postgrad)`,
      `Scanning ${notes.size} notes`,
      "Checking for duplicate and near-duplicate concepts…",
      "Checking for missing cross-links between clusters…",
      "Normalising tags",
      "Vault is consistent: 0 broken wikilinks",
    ];
    for (const s of steps) {
      if (cancelRequested) {
        log(run, "Cancelled by user");
        finishRun(run, { status: "cancelled" });
        return;
      }
      log(run, s);
      await sleep(550);
    }
    log(run, "Done");
    finishRun(run, { status: "succeeded", summary: `Reviewed ${notes.size} notes. No duplicates found; tags and links are consistent.` });
    emit("vault:changed", null);
  }

  function processInboxSync(): AgentRun {
    const todo = captures.filter((c) => c.status === "pending");
    if (todo.length === 0) throw new Error("Nothing to process: the inbox has no pending captures.");
    const run = startRun("ingest", todo.map((c) => c.id));
    void ingest(run);
    return clone(run);
  }

  let captureCount = 0;
  function makeCapture(): Capture {
    const prepared = incomingPool.filter((n) => !notes.has(n.id) && !captures.some((c) => c.title === n.captureTitle));
    const pick = prepared[0];
    const id = nextId("cap");
    captureCount++;
    const c: Capture = {
      id,
      capturedAt: iso(now()),
      title: pick?.captureTitle ?? `Reading session ${captureCount} — Wikipedia`,
      app: pick?.captureApp ?? "Safari",
      url: pick ? pick.captureUrl : "https://en.wikipedia.org/wiki/Special:Random",
      documentPath: null,
      screenshotPath: `${settings.vaultPath}/.postgrad/captures/${id}.png`,
      chars: 2400 + ((captureCount * 977) % 3800),
      status: "pending",
      error: null,
    };
    captures.unshift(c);
    emit("capture:created", clone(c));
    if (settings.autoProcess && activeAgent() && !runningRun()) {
      setTimeout(() => {
        try {
          processInboxSync();
        } catch {
          /* nothing pending or already running */
        }
      }, 400 * speed);
    }
    return c;
  }

  // ── simulated mouse shake (browser only) ──────────────────────────────────────────────
  // Shaking the pointer over the page for `shakeSeconds` behaves like the real global
  // listener: progress events while shaking, then a capture.
  if (typeof window !== "undefined" && typeof window.addEventListener === "function") {
    let lastX: number | null = null;
    let lastDir = 0;
    let reversals: number[] = [];
    let shakeStart: number | null = null;
    let cooldownUntil = 0;
    let idleTimer: ReturnType<typeof setTimeout> | null = null;
    const reset = () => {
      if (shakeStart !== null) emit("shake:progress", { progress: 0 });
      shakeStart = null;
      reversals = [];
    };
    window.addEventListener("mousemove", (e) => {
      const t = performance.now();
      if (!settings.shakeEnabled || !permissions.screenRecording || t < cooldownUntil) return;
      if (lastX !== null) {
        const dx = e.clientX - lastX;
        const minDx = { low: 14, medium: 8, high: 4 }[settings.shakeSensitivity];
        if (Math.abs(dx) >= minDx) {
          const dir = Math.sign(dx);
          if (lastDir !== 0 && dir !== lastDir) reversals.push(t);
          lastDir = dir;
          lastX = e.clientX;
        }
      } else lastX = e.clientX;
      reversals = reversals.filter((r) => t - r < 700);
      if (reversals.length >= 3) {
        if (shakeStart === null) shakeStart = t;
        const progress = Math.min(1, (t - shakeStart) / (settings.shakeSeconds * 1000));
        emit("shake:progress", { progress });
        if (progress >= 1) {
          cooldownUntil = t + 2500;
          shakeStart = null;
          reversals = [];
          emit("shake:triggered", null);
          makeCapture();
          setTimeout(() => emit("shake:progress", { progress: 0 }), 900);
        }
      } else if (shakeStart !== null) reset();
      if (idleTimer) clearTimeout(idleTimer);
      idleTimer = setTimeout(reset, 450);
    });
  }

  // ── Backend implementation ────────────────────────────────────────────────────────────
  return {
    emit,

    getSettings: () => delay(clone(settings)),
    setSettings: (next) => {
      settings = { ...next, shakeSeconds: clamp(next.shakeSeconds, 0.5, 10), newCardsPerDay: Math.round(clamp(next.newCardsPerDay, 0, 200)) };
      return delay(clone(settings));
    },
    getStatus: () => delay(buildStatus()),
    requestPermission: async (kind) => {
      await sleep(500);
      permissions[kind] = true; // the real app opens System Settings; the mock just grants it
    },
    openVaultFolder: () => delay(undefined),
    openNoteExternal: (id) => {
      if (!notes.has(id)) return Promise.reject(new Error(`Note not found: ${id}`));
      return delay(undefined);
    },

    captureNow: async () => {
      if (!permissions.screenRecording) throw new Error("Screen Recording permission is required to take a screenshot.");
      await sleep(250);
      return clone(makeCapture());
    },
    listCaptures: () => delay(clone(captures)),
    deleteCapture: (id) => {
      const i = captures.findIndex((c) => c.id === id);
      if (i === -1) return Promise.reject(new Error(`Capture not found: ${id}`));
      if (captures[i]?.status === "processing") return Promise.reject(new Error("This capture is being processed. Cancel the run first."));
      captures.splice(i, 1);
      return delay(undefined);
    },
    retryCapture: (id) => {
      const c = captures.find((x) => x.id === id);
      if (!c) return Promise.reject(new Error(`Capture not found: ${id}`));
      updateCapture(c, { status: "pending", error: null });
      return delay(clone(c));
    },

    processInbox: async () => {
      await sleep(80);
      return processInboxSync();
    },
    reorganize: async () => {
      await sleep(80);
      const run = startRun("reorganize", []);
      void reorganizeRun(run);
      return clone(run);
    },
    cancelAgentRun: () => {
      if (runningRun()) cancelRequested = true;
      return delay(undefined);
    },
    listAgentRuns: () => delay(clone(runs)),
    getAgentLog: (runId) => delay((logs.get(runId) ?? []).join("\n")),

    getGraph: () => delay(buildGraph()),
    getNote: (id) => {
      try {
        return delay(buildNote(id));
      } catch (e) {
        return Promise.reject(e);
      }
    },
    searchNotes: (query) => {
      const q = query.trim().toLowerCase();
      if (!q) return delay<SearchHit[]>([]);
      const hits: (SearchHit & { score: number })[] = [];
      for (const n of notes.values()) {
        const title = n.title.toLowerCase();
        const text = noteBody(toMarkdown(n), n.title).replace(/\[\[([^\]|]+\|)?([^\]]+)\]\]/g, "$2").replace(/[`*#>|]/g, "").replace(/\s+/g, " ");
        const at = text.toLowerCase().indexOf(q);
        let score = 0;
        if (title === q) score = 100;
        else if (title.startsWith(q)) score = 80;
        else if (title.includes(q)) score = 60;
        else if (n.tags.some((t) => t.includes(q))) score = 30;
        else if (at !== -1) score = 20;
        if (!score) continue;
        const from = at === -1 ? 0 : Math.max(0, at - 40);
        const snippet = (from > 0 ? "…" : "") + text.slice(from, from + 140).trim() + (text.length > from + 140 ? "…" : "");
        hits.push({ id: n.id, title: n.title, kind: n.kind, snippet, score });
      }
      hits.sort((a, b) => b.score - a.score || a.title.localeCompare(b.title));
      return delay(hits.slice(0, 12).map(({ score: _score, ...h }) => h), 40);
    },

    listDueCards: (limit) => delay(clone(dueQueue(cards, reviewLog, settings.newCardsPerDay, limit, now()))),
    gradeCard: (cardId, rating: Rating) => {
      const i = cards.findIndex((c) => c.id === cardId);
      const card = cards[i];
      if (!card) return Promise.reject(new Error(`Card not found: ${cardId}`));
      const t = now();
      reviewLog.push({ at: t, cardId, wasNew: card.state === "new" });
      const next = schedule(card, rating, t);
      cards[i] = next;
      return delay(clone(next));
    },
    getReviewStats: () => delay(computeStats(cards, reviewLog, pastReviewDays, settings.newCardsPerDay, now())),

    on(event, handler) {
      let set = listeners.get(event);
      if (!set) listeners.set(event, (set = new Set()));
      set.add(handler as (p: never) => void);
      return () => {
        set.delete(handler as (p: never) => void);
      };
    },

    screenshotSrc: (capture) => (capture.screenshotPath ? placeholderScreenshot(capture) : null),
  };
}

function clamp(n: number, lo: number, hi: number): number {
  return Number.isFinite(n) ? Math.min(hi, Math.max(lo, n)) : lo;
}

const placeholderCache = new Map<string, string>();

/** A generated stand-in for a screenshot: a browser/PDF window with lines of "text". */
export function placeholderScreenshot(c: Capture): string {
  const cached = placeholderCache.get(c.id);
  if (cached) return cached;
  let h = 0;
  for (const ch of c.id + c.title) h = (Math.imul(h, 31) + ch.charCodeAt(0)) >>> 0;
  const rnd = () => ((h = (Math.imul(h, 1664525) + 1013904223) >>> 0) / 4294967296);
  const pdf = !c.url;
  const page = pdf ? "#f4f1ea" : "#ffffff";
  const ink = "#3a3d45";
  let lines = "";
  let y = 62;
  for (let i = 0; i < 13; i++) {
    const para = i % 5 === 4;
    const w = para ? 60 + rnd() * 90 : 150 + rnd() * 60;
    lines += `<rect x="${pdf ? 62 : 44}" y="${y}" width="${w.toFixed(0)}" height="4" rx="2" fill="${ink}" opacity="0.32"/>`;
    y += para ? 16 : 9;
  }
  const svg =
    `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 320 200" width="320" height="200">` +
    `<rect width="320" height="200" fill="${pdf ? "#6f7480" : "#dfe1e6"}"/>` +
    `<rect width="320" height="22" fill="#c9ccd3"/>` +
    `<circle cx="12" cy="11" r="3.5" fill="#ee6a5f"/><circle cx="24" cy="11" r="3.5" fill="#f5be4f"/><circle cx="36" cy="11" r="3.5" fill="#61c554"/>` +
    (pdf ? "" : `<rect x="70" y="5" width="180" height="12" rx="6" fill="#eef0f3"/>`) +
    `<rect x="${pdf ? 46 : 28}" y="${pdf ? 30 : 22}" width="${pdf ? 228 : 264}" height="180" fill="${page}"/>` +
    `<rect x="${pdf ? 62 : 44}" y="42" width="${(90 + rnd() * 70).toFixed(0)}" height="8" rx="2" fill="${ink}" opacity="0.75"/>` +
    lines +
    (pdf ? "" : `<rect x="228" y="62" width="52" height="64" fill="#cfd4dc"/>`) +
    `</svg>`;
  const url = `data:image/svg+xml;utf8,${encodeURIComponent(svg)}`;
  placeholderCache.set(c.id, url);
  return url;
}
