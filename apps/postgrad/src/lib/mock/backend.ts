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
  NoteSource,
  Rating,
  SearchHit,
  Settings,
  Status,
  TutorMessage,
  TutorSession,
} from "../types";
import { hasTitle } from "../captures";
import { CURATOR_TITLE, sessionKind } from "../curator";
import { masteryByNote } from "../tutor";
import { linkKey, noteBody, tokenizeWikilinks } from "../wikilinks";
import { curatorTitle, curatorTurn, type CuratorOp, type CuratorVault } from "./curator";
import { computeStats, dueQueue, isDue, schedule, startOfDay, type ReviewLogEntry } from "./scheduler";
import { createTutorState, streamChunks, tutorCompleted, tutorOverall, tutorSkills, tutorTurn, type MockTutorState, type SkillSeed } from "./tutor";
import { incomingNotes, legacySourceNotes, seedNotes, seedProvenance, type IncomingNote, type SeedNote } from "./vault";

/**
 * In-memory stand-in for the Tauri backend, used whenever the UI runs in a plain browser.
 * It keeps real state (captures, cards, runs, notes) and emits the same events the Rust side
 * does, so every screen behaves as it will in the app.
 */

/** `legacy` is a vault from before provenance moved onto notes: it still has notes of kind "source". */
export type MockScenario = "default" | "empty" | "no-agent" | "no-permission" | "tutor-fail" | "legacy";

/** Survives a page reload, so the mock can tell that the app was "restarted" after a permission request. */
type MockStorage = Pick<Storage, "getItem" | "setItem">;
const SCREEN_RECORDING_REQUESTED = "postgrad.mock.screenRecordingRequested";

export type MockOptions = {
  scenario?: MockScenario;
  /** Multiplier for simulated latencies and agent pacing. 0 makes everything immediate. */
  speed?: number;
  now?: () => number;
  /** Defaults to sessionStorage when there is one. */
  storage?: MockStorage | null;
  /** What `restartApp` does. Defaults to reloading the page. */
  restart?: () => void;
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
  const storage: MockStorage | null = opts.storage !== undefined ? opts.storage : safeSessionStorage();
  // macOS applies a Screen Recording grant only once the app has restarted. The mock mirrors
  // that: asking for it changes nothing until the page has been reloaded (`restartApp`).
  const permissions = {
    screenRecording: scenario !== "no-permission" || storage?.getItem(SCREEN_RECORDING_REQUESTED) === "1",
    accessibility: scenario !== "no-agent" && scenario !== "no-permission",
  };
  const agents: { claude: string | null; codex: string | null } =
    scenario === "no-agent"
      ? { claude: null, codex: null }
      : { claude: "/Users/you/.local/bin/claude", codex: "/opt/homebrew/bin/codex" };

  const notes = new Map<string, StoredNote>();
  /** Notes the graph chat deleted or merged away (the vault's `.trash/`). */
  const trash = new Map<string, StoredNote>();
  const cards: Card[] = [];
  const captures: Capture[] = [];
  const runs: AgentRun[] = [];
  const logs = new Map<string, string[]>();
  const reviewLog: ReviewLogEntry[] = [];
  const pastReviewDays = new Set<number>();
  const incomingPool: IncomingNote[] = [...incomingNotes];
  const tutors = new Map<string, StoredTutor>();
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
      // A processed capture knows which notes were written from it, and they know it back.
      const from = status === "processed" ? seedProvenance.find((p) => (url ? p.url === url : !!documentPath && !!p.document && p.document.split("/").pop() === documentPath.split("/").pop())) : undefined;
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
        notes: (from?.notes ?? []).filter((n) => notes.has(n)),
      };
    };
    if (scenario === "legacy") for (const seed of legacySourceNotes) addNote(seed, t0 - 18 * DAY, () => ({}));
    captures.push(
      // The window title could not be read: the agent will title this one when it processes it.
      cap(2 * MIN, "", "", null, null, 0, "pending"),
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
      // Processed captures carry the title the agent gave them.
      cap(26 * HOUR, "Julius Caesar (Wikipedia)", "Safari", "https://en.wikipedia.org/wiki/Julius_Caesar", null, 6480, "processed"),
      cap(2 * DAY, "CRISPR–Cas9 genome engineering", "Preview", null, "/Users/you/Downloads/doudna-charpentier-2014.pdf", 6120, "processed"),
      cap(4 * DAY, "Symbiogenesis: the origin of organelles", "Safari", "https://en.wikipedia.org/wiki/Symbiogenesis", null, 4875, "processed"),
      cap(6 * DAY, "The central dogma of molecular biology", "Safari", "https://en.wikipedia.org/wiki/Central_dogma_of_molecular_biology", null, 3991, "processed"),
      cap(9 * DAY, "The Second Punic War", "Arc", "https://en.wikipedia.org/wiki/Second_Punic_War", null, 5602, "processed"),
    );
    // Provenance lives on the notes themselves (new vaults have no separate "source" notes).
    if (scenario !== "legacy") {
      for (const p of seedProvenance) {
        const from = captures.find((c) => c.status === "processed" && (p.url ? c.url === p.url : !!p.document && !!c.documentPath && c.documentPath.split("/").pop() === p.document.split("/").pop()));
        for (const id of p.notes) {
          const n = notes.get(id);
          if (n) n.sources = [...(n.sources ?? []), { title: p.title, url: p.url, capture: from?.id ?? null }];
        }
      }
    }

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
    const failed = captures.find((c) => c.status === "failed");
    const crispr = captures.find((c) => c.documentPath?.endsWith("doudna-charpentier-2014.pdf"));
    const symbio = captures.find((c) => c.url?.endsWith("/Symbiogenesis"));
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
      "Wrote 6 notes (CRISPR, Virus, Endosymbiosis, Mitochondrion, ATP, Horizontal gene transfer) and linked Enzyme and Protein folding. Added 13 flashcards.",
      null,
      [
        "$ claude -p --output-format stream-json (cwd: ~/postgrad)",
        "Reading 2 captures from inbox",
        "Looking at screenshot: “The new frontier of genome engineering with CRISPR-Cas9”",
        "Fetching the article for full context (web access on)",
        "Writing concepts/crispr.md",
        "Writing concepts/virus.md",
        "Linking concepts/enzyme.md ↔ concepts/crispr.md",
        "Looking at screenshot: “Symbiogenesis — Wikipedia”",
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
    const mastery = noteMastery();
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
        mastery: mastery.get(n.id) ?? null,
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
      mastery: noteMastery().get(id) ?? null,
      sources: clone(n.sources ?? []),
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
    if (curatorBusy()) throw new Error("The graph chat is editing your vault. Wait for it to finish, or stop it first.");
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
    // Otherwise take one that no other waiting capture is about.
    const waiting = captures.filter((o) => o !== c && (o.status === "pending" || o.status === "processing"));
    if (i === -1) i = incomingPool.findIndex((n) => !notes.has(n.id) && !waiting.some((o) => n.match.test(o.title)));
    if (i === -1) i = incomingPool.findIndex((n) => !notes.has(n.id));
    if (i !== -1) {
      const [n] = incomingPool.splice(i, 1);
      if (n) return n;
    }
    // Nothing prepared for this capture: write a short stub that still links into the vault.
    const title = (hasTitle(c) ? c.title.replace(/\s+[—–-]\s+Wikipedia$/, "").slice(0, 80) : "") || `Reading notes ${c.id.slice(-4)}`;
    const slug = linkKey(title) || c.id;
    const related = [...notes.values()].find((n) => n.kind === "concept");
    return {
      id: `concepts/${slug}`,
      title,
      kind: "concept",
      tags: ["unsorted"],
      body: `Notes written from ${hasTitle(c) ? `a capture of “${c.title}”` : "an untitled capture"}${c.app ? ` in ${c.app}` : ""}.\n\nThis is placeholder content from the mock agent.${related ? ` Related: [[${related.title}]].` : ""}`,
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
      log(run, hasTitle(c) ? `Looking at screenshot: “${c.title}”` : "Looking at screenshot (the window title is unknown)");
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

      // Where the note came from is recorded on the note itself, not in a separate "source" note.
      const provenance: NoteSource = { title: hasTitle(c) ? c.title : note.title, url: c.url, capture: c.id };
      log(run, `Writing ${note.id}.md`);
      addNote({ ...note, sources: [provenance] }, now(), () => ({}));
      written.push(note.title);
      newCards += note.cards.length;
      const touched = [note.id];
      // Give the new note a backlink from one existing neighbour, as a real agent would.
      const neighbour = related[0];
      if (neighbour && !neighbour.body.includes(`[[${note.title}]]`)) {
        neighbour.body += `\n\nSee also [[${note.title}]].`;
        touched.push(neighbour.id);
        log(run, `Linking ${neighbour.id}.md ↔ ${note.id}.md`);
      }
      await sleep(300);
      log(run, `Writing ${note.cards.length} flashcard${note.cards.length === 1 ? "" : "s"}`);
      // The agent titles the capture after what it turned out to be about.
      log(run, `Titling the capture: “${note.title}”`);
      updateCapture(c, { status: "processed", error: null, title: note.title, notes: touched });
      emit("vault:changed", null);
      await sleep(250);
    }
    if (cancelled()) return;
    log(run, "Done");
    finishRun(run, {
      status: "succeeded",
      summary: `Wrote ${written.length} note${written.length === 1 ? "" : "s"} (${written.join(", ")}) and titled ${todo.length} capture${todo.length === 1 ? "" : "s"}. Added ${newCards} flashcard${newCards === 1 ? "" : "s"}.`,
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
      screenshotPath: permissions.screenRecording ? `${settings.vaultPath}/.postgrad/captures/${id}.png` : null,
      chars: 2400 + ((captureCount * 977) % 3800),
      status: "pending",
      error: null,
      notes: [],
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

  // ── simulated tutor ───────────────────────────────────────────────────────────────────
  type StoredTutor = {
    session: TutorSession;
    messages: TutorMessage[];
    /** The Socratic state machine; a curator chat has none. */
    state: MockTutorState | null;
    /** Curator chats: an operation the last reply proposed, which "merge them" carries out. */
    pending: CuratorOp | null;
    /** Turns attempted so far; the `tutor-fail` scenario fails the first and the third. */
    attempts: number;
    /** Bumped to abandon the turn in flight (cancel, delete). */
    token: number;
  };

  function listTutorSessions(): TutorSession[] {
    return [...tutors.values()].map((t) => t.session).sort((a, b) => Date.parse(b.updatedAt) - Date.parse(a.updatedAt));
  }

  function noteMastery(): Map<string, number> {
    return masteryByNote([...tutors.values()].map((t) => t.session));
  }

  function syncTutor(st: StoredTutor) {
    if (!st.state) return;
    st.session.targetLevel = st.state.targetLevel;
    st.session.skills = tutorSkills(st.state);
    st.session.overall = tutorOverall(st.state);
    st.session.completed = tutorCompleted(st.state);
  }

  function seedFor(n: StoredNote): SkillSeed {
    const bank = cards.filter((c) => c.noteId === n.id).map((c) => ({ q: c.question, ref: c.answer }));
    return { name: n.title, note: n.id, bank };
  }

  /** Decide what a session covers: the chosen notes, or notes matching a free-text topic. */
  function tutorCurriculum(topic: string | null, ids: string[]): { title: string; topic: string; seeds: SkillSeed[]; noteIds: string[] } {
    let chosen = ids.map((id) => notes.get(id)).filter((n): n is StoredNote => !!n);
    if (chosen.length === 0 && topic) {
      // Whole-word matches against titles and tags, ignoring filler words.
      const words = new Set(topic.toLowerCase().split(/[^a-z0-9]+/).filter((w) => w.length >= 4 && !/^(what|when|where|which|while|with|work|works|does|from|that|this|they|about|into|fell|fall)$/.test(w)));
      chosen = [...notes.values()]
        .filter((n) => n.kind === "concept" && (n.title.toLowerCase().split(/[^a-z0-9]+/).some((w) => words.has(w)) || n.tags.some((t) => words.has(t))))
        .slice(0, 6);
    }
    const concepts = chosen.filter((n) => n.kind === "concept");
    const used = (concepts.length ? concepts : chosen).slice(0, 8);
    // A single note is too little for a session: bring in what it links to.
    if (used.length > 0 && used.length < 4) {
      const idx = titleIndex();
      for (const n of [...used]) {
        for (const o of outgoing(n, idx)) {
          if (used.length >= 4) break;
          if (o.kind === "concept" && !used.includes(o)) used.push(o);
        }
      }
    }
    const first = used[0];
    const title = topic ?? first?.title ?? "Untitled";
    return { title, topic: topic ?? used.map((n) => n.title).join(", "), seeds: used.map(seedFor), noteIds: chosen.map((n) => n.id) };
  }

  async function runTutorTurn(st: StoredTutor, userText: string | null) {
    const id = st.session.id;
    const token = ++st.token;
    const live = () => st.token === token && tutors.get(id) === st;
    Object.assign(st.session, { status: "thinking", error: null, updatedAt: iso(now()) });
    emit("tutor:session", clone(st.session));
    await sleep(900);
    if (!live()) return;
    st.attempts++;
    if (scenario === "tutor-fail" && (st.attempts === 1 || st.attempts === 3)) {
      const cli = st.session.agent === "claude" ? "claude" : "codex";
      Object.assign(st.session, { status: "failed", updatedAt: iso(now()), error: `The agent exited before replying (${cli}: 529 overloaded_error — the model is temporarily overloaded). Your progress is saved.` });
      emit("tutor:session", clone(st.session));
      return;
    }
    if (!st.state) return;
    const { reply, state } = tutorTurn(st.state, userText);
    const messageId = nextId("tmsg");
    for (const text of streamChunks(reply)) {
      emit("tutor:delta", { sessionId: id, messageId, text });
      await sleep(55);
      if (!live()) return; // stopped mid-reply: the turn is discarded
    }
    st.state = state;
    const message: TutorMessage = { id: messageId, role: "tutor", text: reply, createdAt: iso(now()) };
    st.messages.push(message);
    syncTutor(st);
    Object.assign(st.session, { status: "idle", updatedAt: message.createdAt });
    emit("tutor:message", { sessionId: id, message: clone(message) });
    emit("tutor:session", clone(st.session));
  }

  /** Play a scripted learner against the tutor to produce a session with a real history. */
  function seedTutor(title: string, ids: string[], agent: AgentKind, startedAgo: number, answers: ("strong" | "partial" | "weak" | string)[] | "all") {
    const { topic, seeds, noteIds } = tutorCurriculum(null, ids);
    let state = createTutorState(title, seeds, 4);
    const messages: TutorMessage[] = [];
    let at = t0 - startedAgo;
    const say = (role: TutorMessage["role"], text: string) => {
      at += role === "tutor" ? 9_000 : 48_000;
      messages.push({ id: nextId("tmsg"), role, text, createdAt: iso(at) });
    };
    const answerFor = (kind: string): string => {
      const refText = state.pending?.qa.ref;
      if (kind === "strong") return refText ?? "They are one story told three ways: each idea sets up the next, and together they explain why the old arrangement could not survive its own success.";
      if (kind === "partial") return "Something about the way it is counted, I think.";
      if (kind === "weak") return "I don't know.";
      return kind;
    };
    let turn = tutorTurn(state, null);
    state = turn.state;
    say("tutor", turn.reply);
    for (let i = 0; answers === "all" ? !tutorCompleted(state) && i < 80 : i < answers.length; i++) {
      const text = answerFor(answers === "all" ? "strong" : (answers[i] as string));
      say("user", text);
      turn = tutorTurn(state, text);
      state = turn.state;
      say("tutor", turn.reply);
    }
    const st: StoredTutor = {
      session: { id: nextId("tutor"), kind: "tutor", title, topic, noteIds, agent, createdAt: iso(t0 - startedAgo), updatedAt: iso(at), status: "idle", targetLevel: 4, skills: [], overall: 0, completed: false, error: null },
      messages,
      state,
      pending: null,
      attempts: 2, // seeded sessions are past the turns the `tutor-fail` scenario fails
      token: 0,
    };
    syncTutor(st);
    tutors.set(st.session.id, st);
  }

  if (scenario !== "empty") {
    seedTutor(
      "The fall of the Roman Republic",
      ["concepts/roman-republic", "concepts/gracchi-brothers", "concepts/marian-reforms", "concepts/sulla", "concepts/julius-caesar"],
      "claude",
      3 * DAY,
      "all",
    );
    seedTutor(
      "Entropy and information",
      ["concepts/entropy", "concepts/second-law-of-thermodynamics", "concepts/boltzmanns-entropy-formula", "concepts/microstates-and-macrostates", "concepts/shannon-entropy", "concepts/landauers-principle", "concepts/maxwells-demon"],
      "claude",
      2 * HOUR,
      ["strong", "partial", "strong", "weak", "strong", "weak", "It is the least heat you must give off to erase one bit.", "strong", "strong", "Show progress", "partial"],
    );
  }

  // ── simulated graph chat ("curator") ──────────────────────────────────────────────────
  const curatorVault: CuratorVault<StoredNote, Card> = {
    notes,
    cards,
    trash,
    create(from, { id, title, body }) {
      const note: StoredNote = { id, title, body, kind: "concept", tags: [...from.tags], cards: [], sources: clone(from.sources ?? []), createdAt: now() };
      notes.set(id, note);
      return note;
    },
  };

  /** True while a graph chat is working: only one thing may edit the vault at a time. */
  function curatorBusy(except?: StoredTutor): boolean {
    return [...tutors.values()].some((t) => t !== except && sessionKind(t.session) === "curator" && t.session.status === "thinking");
  }

  /** After a merge or delete: captures, sources and tutor sessions follow the notes that moved. */
  function followRemoved(removed: string[], redirects: Record<string, string>) {
    if (removed.length === 0) return;
    const gone = new Set(removed);
    const follow = (ids: string[]) => [...new Set(ids.flatMap((id) => (gone.has(id) ? (redirects[id] ?? []) : id)))];
    for (const c of captures) if (c.notes.some((id) => gone.has(id))) c.notes = follow(c.notes);
    for (const t of tutors.values()) {
      if (!t.state) continue;
      let touched = false;
      for (const k of t.state.skills) if (k.note && gone.has(k.note)) {
        k.note = redirects[k.note] ?? null;
        touched = true;
      }
      if (t.session.noteIds.some((id) => gone.has(id))) {
        t.session.noteIds = follow(t.session.noteIds);
        touched = true;
      }
      if (touched) syncTutor(t);
    }
  }

  function createCurator(agent: AgentKind, at: number): StoredTutor {
    const t = iso(at);
    const st: StoredTutor = {
      session: { id: nextId("chat"), kind: "curator", title: CURATOR_TITLE, topic: "", noteIds: [], agent, createdAt: t, updatedAt: t, status: "idle", targetLevel: 0, skills: [], overall: 0, completed: false, error: null },
      messages: [],
      state: null,
      pending: null,
      attempts: 0,
      token: 0,
    };
    tutors.set(st.session.id, st);
    return st;
  }

  async function runCuratorTurn(st: StoredTutor, userText: string, contextNoteIds: string[]) {
    const id = st.session.id;
    const token = ++st.token;
    const live = () => st.token === token && tutors.get(id) === st;
    Object.assign(st.session, { status: "thinking", error: null, updatedAt: iso(now()) });
    emit("tutor:session", clone(st.session));
    await sleep(700);
    if (!live()) return;
    st.attempts++;
    if (scenario === "tutor-fail" && st.attempts === 1) {
      Object.assign(st.session, { status: "failed", updatedAt: iso(now()), error: `The agent exited before replying (${st.session.agent}: 529 overloaded_error — the model is temporarily overloaded). Nothing was changed in your vault.` });
      emit("tutor:session", clone(st.session));
      return;
    }
    // The edit happens here; the UI hears about it (`vault:changed`) when the turn is over.
    const result = curatorTurn(curatorVault, userText, contextNoteIds, st.pending);
    st.pending = result.pending;
    followRemoved(result.removed, result.redirects);
    for (const line of result.activity) {
      emit("tutor:activity", { sessionId: id, line });
      await sleep(420);
      // Stopped mid-turn: what the agent already did to the vault stays done.
      if (!live()) return void (result.changed && emit("vault:changed", null));
    }
    const messageId = nextId("tmsg");
    for (const text of streamChunks(result.reply, 3)) {
      emit("tutor:delta", { sessionId: id, messageId, text });
      await sleep(45);
      if (!live()) return void (result.changed && emit("vault:changed", null));
    }
    const message: TutorMessage = { id: messageId, role: "tutor", text: result.reply, createdAt: iso(now()) };
    st.messages.push(message);
    Object.assign(st.session, { status: "idle", updatedAt: message.createdAt });
    emit("tutor:message", { sessionId: id, message: clone(message) });
    emit("tutor:session", clone(st.session));
    emit("vault:changed", null);
  }

  // An earlier graph chat, so that there is something to switch back to.
  if (scenario !== "empty") {
    const agent = activeAgent() ?? "claude";
    const st = createCurator(agent, t0 - 5 * DAY);
    const ask = "Add links between ATP and Gibbs free energy";
    const answer = curatorTurn(curatorVault, ask, []);
    st.messages.push(
      { id: nextId("tmsg"), role: "user", text: ask, createdAt: iso(t0 - 5 * DAY) },
      { id: nextId("tmsg"), role: "tutor", text: answer.reply, createdAt: iso(t0 - 5 * DAY + 14_000) },
    );
    Object.assign(st.session, { title: curatorTitle(ask), updatedAt: iso(t0 - 5 * DAY + 14_000) });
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
      // The real app shows the macOS prompt and opens System Settings. Screen Recording only
      // takes effect after a restart; Accessibility is picked up at once.
      if (kind === "screenRecording") storage?.setItem(SCREEN_RECORDING_REQUESTED, "1");
      else permissions[kind] = true;
    },
    restartApp: async () => {
      await sleep(150);
      if (opts.restart) opts.restart();
      else if (typeof window !== "undefined") window.location.reload();
    },
    openVaultFolder: () => delay(undefined),
    openNoteExternal: (id) => {
      if (!notes.has(id)) return Promise.reject(new Error(`Note not found: ${id}`));
      return delay(undefined);
    },

    captureNow: async () => {
      await sleep(250);
      if (!permissions.screenRecording) {
        emit("capture:notice", {
          kind: "noScreenRecording",
          message: "Screen Recording permission is not granted yet, so this capture has no screenshot.",
          action: "grantScreenRecording",
        });
      }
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

    tutorListSessions: () => delay(clone(listTutorSessions())),
    tutorStart: async ({ kind, topic, noteIds, targetLevel }) => {
      await sleep(80);
      const agent = activeAgent();
      if (kind === "curator") {
        if (!agent) throw new Error("No agent CLI found. Install Claude Code or Codex to use the graph chat.");
        // No first message: the chat waits, idle, for the user's request.
        return clone(createCurator(agent, now()).session);
      }
      if (!agent) throw new Error("No agent CLI found. Install Claude Code or Codex to use the tutor.");
      const cleanTopic = topic?.trim() || null;
      const ids = noteIds.filter((id) => notes.has(id));
      if (!cleanTopic && ids.length === 0) throw new Error("Choose a topic or at least one note to study.");
      const { title, topic: topicText, seeds, noteIds: used } = tutorCurriculum(cleanTopic, ids);
      const t = iso(now());
      const st: StoredTutor = {
        session: { id: nextId("tutor"), kind: "tutor", title, topic: topicText, noteIds: used, agent, createdAt: t, updatedAt: t, status: "idle", targetLevel: 4, skills: [], overall: 0, completed: false, error: null },
        messages: [],
        state: createTutorState(title, seeds, targetLevel),
        pending: null,
        attempts: 0,
        token: 0,
      };
      syncTutor(st);
      tutors.set(st.session.id, st);
      void runTutorTurn(st, null);
      return clone(st.session);
    },
    tutorGetSession: (id) => {
      const st = tutors.get(id);
      if (!st) return Promise.reject(new Error(`Tutor session not found: ${id}`));
      return delay({ session: clone(st.session), messages: clone(st.messages) });
    },
    tutorSend: async (id, text, contextNoteIds = []) => {
      await sleep(40);
      const st = tutors.get(id);
      if (!st) throw new Error(`Tutor session not found: ${id}`);
      const curator = sessionKind(st.session) === "curator";
      if (st.session.status === "thinking") throw new Error(curator ? "The agent is still working on your last request. Wait for it to finish or stop it first." : "The tutor is still replying. Wait for it to finish or stop it first.");
      if (!activeAgent()) throw new Error(`No agent CLI found. Install Claude Code or Codex to use the ${curator ? "graph chat" : "tutor"}.`);
      const body = text.trim();
      if (!body) throw new Error("Write a message first.");
      if (curator) {
        // Only one thing may edit the vault at a time.
        const run = runningRun();
        if (run) throw new Error(`The agent is busy ${run.kind === "ingest" ? "processing your inbox" : "reorganizing your vault"}. Try again when that run has finished.`);
        if (curatorBusy(st)) throw new Error("Another graph chat is editing your vault. Try again when it has finished.");
      }
      // Resending the message of a failed or stopped turn retries it rather than repeating it.
      const last = st.messages[st.messages.length - 1];
      let message: TutorMessage;
      if (last && last.role === "user" && last.text === body) message = last;
      else {
        message = { id: nextId("tmsg"), role: "user", text: body, createdAt: iso(now()) };
        st.messages.push(message);
        emit("tutor:message", { sessionId: id, message: clone(message) });
      }
      if (curator) {
        if (st.session.title === CURATOR_TITLE) st.session.title = curatorTitle(body);
        void runCuratorTurn(st, body, contextNoteIds.filter((n) => notes.has(n)));
      } else void runTutorTurn(st, body);
      return clone(message);
    },
    tutorCancel: (id) => {
      const st = tutors.get(id);
      if (st && st.session.status === "thinking") {
        st.token++;
        st.session.status = "idle";
        st.session.updatedAt = iso(now());
        emit("tutor:session", clone(st.session));
      }
      return delay(undefined);
    },
    tutorDeleteSession: (id) => {
      const st = tutors.get(id);
      if (!st) return Promise.reject(new Error(`Tutor session not found: ${id}`));
      st.token++;
      tutors.delete(id);
      return delay(undefined);
    },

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

function safeSessionStorage(): MockStorage | null {
  try {
    return typeof sessionStorage !== "undefined" ? sessionStorage : null;
  } catch {
    return null;
  }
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
