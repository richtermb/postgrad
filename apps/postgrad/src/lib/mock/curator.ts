import type { NoteKind, NoteSource } from "../types";
import { linkKey } from "../wikilinks";

/**
 * The mock's graph-chat agent: a scripted "curator" that understands a handful of requests
 * (merge, delete, retitle, link, split, find duplicates) and really carries them out on the
 * in-memory vault, so the UI can be exercised end to end without an agent CLI.
 *
 * Everything here is pure with respect to the vault it is handed: no timers, no events.
 */

export type CuratorNote = { id: string; title: string; kind: NoteKind; tags: string[]; body: string; sources?: NoteSource[] };
export type CuratorCard = { id: string; noteId: string; noteTitle: string; question: string };

export type CuratorVault<N extends CuratorNote = CuratorNote, C extends CuratorCard = CuratorCard> = {
  notes: Map<string, N>;
  /** Mutated in place: cards move between notes on a merge and go away with a deleted note. */
  cards: C[];
  /** Deleted and merged-away notes, by id. Nothing is ever destroyed outright. */
  trash: Map<string, N>;
  /** Add a new note built from an existing one (used by split). */
  create(from: N, note: Pick<CuratorNote, "id" | "title" | "body">): N;
};

export type CuratorOp =
  | { type: "merge"; keep: string; drop: string[] }
  | { type: "delete"; ids: string[] }
  | { type: "rename"; id: string; title: string }
  | { type: "link"; ids: string[] }
  | { type: "split"; id: string }
  | { type: "duplicates" }
  | { type: "clarify"; reply: string }
  | { type: "help" };

export type CuratorResult = {
  op: CuratorOp;
  /** Progress lines, in the order the agent would report them. */
  activity: string[];
  /** Markdown. */
  reply: string;
  /** True when the vault was modified. */
  changed: boolean;
  /** Notes that no longer exist, and for merged ones where they went. */
  removed: string[];
  redirects: Record<string, string>;
  /** An operation the reply proposed; a following "yes" / "merge them" carries it out. */
  pending: CuratorOp | null;
};

const file = (id: string) => `${id}.md`;
const quote = (s: string) => `“${s}”`;
const plural = (n: number, one: string, many = `${one}s`) => `${n} ${n === 1 ? one : many}`;
const list = (items: string[]) => (items.length <= 1 ? (items[0] ?? "") : `${items.slice(0, -1).join(", ")} and ${items[items.length - 1]}`);

// ── Finding the notes a request talks about ──────────────────────────────────────────────

/**
 * Notes named in a request, in the order they are mentioned. Titles match whole words,
 * ignoring case, accents and punctuation; a longer title wins over a shorter one it contains
 * ("Shannon entropy" is not also a mention of "Entropy").
 */
export function mentionedNotes<N extends CuratorNote>(text: string, notes: Iterable<N>): N[] {
  let hay = `-${linkKey(text.replace(/[[\]|/]/g, " "))}-`;
  const byLength = [...notes]
    .map((n) => ({ n, key: linkKey(n.title.replace(/\//g, " ")) }))
    .filter((x) => x.key.length >= 3)
    .sort((a, b) => b.key.length - a.key.length);
  const found: { n: N; at: number }[] = [];
  for (const { n, key } of byLength) {
    const needle = `-${key}-`;
    let at = hay.indexOf(needle);
    if (at === -1) continue;
    found.push({ n, at });
    while (at !== -1) {
      hay = hay.slice(0, at + 1) + "#".repeat(key.length) + hay.slice(at + 1 + key.length);
      at = hay.indexOf(needle);
    }
  }
  return found.sort((a, b) => a.at - b.at).map((f) => f.n);
}

/** A title with its parenthetical and any "— Wikipedia" suffix removed, as a comparison key. */
export function baseKey(title: string): string {
  return linkKey(
    title
      .replace(/\s*\([^)]*\)/g, " ")
      .replace(/\s+[—–-]\s+wikipedia\s*$/i, " ")
      .replace(/\//g, " "),
  );
}

/** Groups of notes that look like the same subject filed twice, best-developed note first. */
export function findDuplicates<N extends CuratorNote>(notes: Iterable<N>): N[][] {
  const groups = new Map<string, N[]>();
  for (const n of notes) {
    const key = baseKey(n.title);
    if (!key) continue;
    const g = groups.get(key);
    if (g) g.push(n);
    else groups.set(key, [n]);
  }
  return [...groups.values()].filter((g) => g.length > 1).map((g) => g.sort(canonicalFirst));
}

/** The note to keep comes first: a plain title beats one with a parenthetical, then the longer body. */
function canonicalFirst(a: CuratorNote, b: CuratorNote): number {
  const plain = (n: CuratorNote) => (baseKey(n.title) === linkKey(n.title.replace(/\//g, " ")) ? 0 : 1);
  return plain(a) - plain(b) || b.body.length - a.body.length || a.title.localeCompare(b.title);
}

// ── Understanding a request ──────────────────────────────────────────────────────────────

const CONFIRM = /^(yes|yep|yeah|ok|okay|sure|do it|go ahead|please do|merge them|merge those|merge both|do that)\b/i;

/** Decide what a request asks for. `context` is the notes the user has open or selected. */
export function parseCuratorRequest<N extends CuratorNote>(text: string, notes: Map<string, N>, context: readonly string[], pending: CuratorOp | null = null): CuratorOp {
  const t = text.trim();
  const lower = t.toLowerCase();
  const ctx = context.map((id) => notes.get(id)).filter((n): n is N => !!n);
  const named = mentionedNotes(t, notes.values());
  const uniq = (xs: N[]) => xs.filter((n, i) => xs.indexOf(n) === i);

  if (pending && CONFIRM.test(lower) && named.length === 0) return pending;

  if (/\b(rename|retitle|re-title)\b/.test(lower)) {
    const m = /\b(?:rename|retitle|re-title)\b(.*?)\b(?:to|as)\b\s*(.+)$/is.exec(t);
    const target = (m ? mentionedNotes(m[1] ?? "", notes.values())[0] : named[0]) ?? ctx[0];
    const title = (m?.[2] ?? "").trim().replace(/^[\s"'“”‘’[]+|[\s"'“”‘’\].]+$/g, "");
    if (!target) return { type: "clarify", reply: "Which note should I retitle? Open it or name it, for example: *Retitle Hannibal to Hannibal Barca*." };
    if (!title) return { type: "clarify", reply: `What should the new title of [[${target.title}]] be?` };
    const clash = [...notes.values()].find((n) => n.id !== target.id && linkKey(n.title) === linkKey(title));
    if (clash) return { type: "clarify", reply: `There is already a note titled [[${clash.title}]]. Two notes cannot share a title — say *merge them* if they are the same subject.` };
    return { type: "rename", id: target.id, title };
  }

  const wantsMerge = /\b(merge|combine|fold|dedupe|deduplicate|consolidate)\b/.test(lower);
  // "Find notes that overlap and suggest merges" is a question; "merge this with its duplicate" is an order.
  if (/\b(duplicates?|overlap(s|ping)?|redundant|near-duplicates?|merges)\b/.test(lower) && (!wantsMerge || /\b(find|suggest|which|any|look|check|show|list)\b/.test(lower))) {
    return { type: "duplicates" };
  }

  if (wantsMerge) {
    const into = /\binto\b(.+)$/is.exec(t);
    const intoNote = into ? mentionedNotes(into[1] ?? "", notes.values())[0] : undefined;
    let pool = uniq(named);
    // "the two notes about X": X names one note; its twin is the note filed under a variant of the title.
    if (pool.length === 1) pool = uniq([...pool, ...[...notes.values()].filter((n) => baseKey(n.title) === baseKey(pool[0]!.title))]);
    if (pool.length < 2) pool = uniq([...pool, ...ctx]);
    if (pool.length === 1) pool = uniq([...pool, ...[...notes.values()].filter((n) => baseKey(n.title) === baseKey(pool[0]!.title))]);
    if (pool.length < 2) return { type: "clarify", reply: "Which notes should I merge? Name two notes, or shift-click them in the graph so they appear above the message box." };
    const keep = intoNote && pool.includes(intoNote) ? intoNote : [...pool].sort(canonicalFirst)[0]!;
    return { type: "merge", keep: keep.id, drop: pool.filter((n) => n !== keep).map((n) => n.id) };
  }

  if (/\b(delete|remove|trash|discard|get rid of)\b/.test(lower)) {
    const targets = named.length ? uniq(named) : ctx;
    if (targets.length === 0) return { type: "clarify", reply: "Which note should I delete? Open it or name it. Deleted notes go to the vault's `.trash/` folder, so nothing is lost." };
    return { type: "delete", ids: targets.map((n) => n.id) };
  }

  if (/\bsplit\b/.test(lower)) {
    const target = named[0] ?? ctx[0];
    if (!target) return { type: "clarify", reply: "Which note should I split? Open it or name it." };
    return { type: "split", id: target.id };
  }

  if (/\b(link|links|connect|cross-link)\b/.test(lower)) {
    const targets = uniq([...named, ...(named.length < 2 ? ctx : [])]);
    if (targets.length < 2) return { type: "clarify", reply: "Which notes should I link? Name two or more, or shift-click them in the graph." };
    return { type: "link", ids: targets.slice(0, 5).map((n) => n.id) };
  }

  return { type: "help" };
}

// ── Rewriting wikilinks ──────────────────────────────────────────────────────────────────

const LINK_RE = /(!?)\[\[([^[\]\n]+?)\]\]/g;

/**
 * Rewrite the wikilinks in `body` whose target is one of `keys` (see `linkKey`): point them at
 * `to`, or with `to === null` replace them by their visible text. Returns the new body and
 * how many links changed.
 */
export function rewriteLinks(body: string, keys: ReadonlySet<string>, to: string | null): [string, number] {
  let count = 0;
  const next = body.replace(LINK_RE, (whole, _bang: string, inner: string) => {
    const pipe = inner.indexOf("|");
    const rawTarget = (pipe === -1 ? inner : inner.slice(0, pipe)).trim();
    const alias = pipe === -1 ? "" : inner.slice(pipe + 1).trim();
    const hash = rawTarget.indexOf("#");
    const target = (hash === -1 ? rawTarget : rawTarget.slice(0, hash)).trim();
    if (!keys.has(linkKey(target))) return whole;
    count++;
    if (to === null) return alias || target.split("/").pop() || target;
    return alias ? `[[${to}|${alias}]]` : `[[${to}]]`;
  });
  return [next, count];
}

/** Every way a wikilink can name a note: its title, its id, and the file's base name. */
export function linkKeysOf(n: Pick<CuratorNote, "id" | "title">): Set<string> {
  return new Set([linkKey(n.title), linkKey(n.id), linkKey(n.id.split("/").pop() ?? n.id)]);
}

function linksTo(body: string, target: Pick<CuratorNote, "id" | "title">): boolean {
  return rewriteLinks(body, linkKeysOf(target), null)[1] > 0;
}

function stripHeading(body: string, title: string): string {
  const m = /^\s*#[ \t]+(.+?)[ \t]*(?:\r?\n|$)/.exec(body);
  return (m && linkKey(m[1] ?? "") === linkKey(title) ? body.slice(m[0].length) : body).trim();
}

function unionSources(a: NoteSource[] | undefined, b: NoteSource[] | undefined): NoteSource[] {
  const out = [...(a ?? [])];
  for (const s of b ?? []) if (!out.some((o) => (o.url && s.url ? o.url === s.url : o.title === s.title))) out.push(s);
  return out;
}

// ── Operations ───────────────────────────────────────────────────────────────────────────

export type MergeOutcome = { relinkedNotes: string[]; relinkedLinks: number; cardsMoved: number; cardsDropped: number };

/**
 * Fold `dropIds` into `keepId`: the text is appended under a heading, tags and sources are
 * united, cards move over (identical questions are kept once), every link to a merged note is
 * re-pointed at the kept one, and the merged notes go to the trash.
 */
export function mergeNotes<N extends CuratorNote, C extends CuratorCard>(vault: CuratorVault<N, C>, keepId: string, dropIds: readonly string[]): MergeOutcome {
  const keep = vault.notes.get(keepId);
  if (!keep) throw new Error(`Note not found: ${keepId}`);
  const out: MergeOutcome = { relinkedNotes: [], relinkedLinks: 0, cardsMoved: 0, cardsDropped: 0 };
  for (const id of dropIds) {
    const drop = vault.notes.get(id);
    if (!drop || drop === keep) continue;
    keep.body = `${keep.body.trimEnd()}\n\n## Merged from ${quote(drop.title)}\n\n${stripHeading(drop.body, drop.title)}`;
    keep.tags = [...new Set([...keep.tags, ...drop.tags])];
    const sources = unionSources(keep.sources, drop.sources);
    if (sources.length) keep.sources = sources;

    const norm = (q: string) => q.trim().toLowerCase().replace(/\s+/g, " ");
    const have = new Set(vault.cards.filter((c) => c.noteId === keep.id).map((c) => norm(c.question)));
    for (let i = vault.cards.length - 1; i >= 0; i--) {
      const c = vault.cards[i]!;
      if (c.noteId !== drop.id) continue;
      if (have.has(norm(c.question))) {
        vault.cards.splice(i, 1);
        out.cardsDropped++;
      } else {
        have.add(norm(c.question));
        c.noteId = keep.id;
        c.noteTitle = keep.title;
        out.cardsMoved++;
      }
    }

    vault.notes.delete(drop.id);
    vault.trash.set(drop.id, drop);
    const keys = linkKeysOf(drop);
    for (const n of vault.notes.values()) {
      if (n === keep) continue;
      const [body, count] = rewriteLinks(n.body, keys, keep.title);
      if (!count) continue;
      n.body = body;
      out.relinkedLinks += count;
      if (!out.relinkedNotes.includes(n.id)) out.relinkedNotes.push(n.id);
    }
    // The kept note must not link to itself, by its own name or by the name it absorbed.
    keep.body = rewriteLinks(keep.body, new Set([...keys, ...linkKeysOf(keep)]), null)[0];
  }
  return out;
}

/** Move notes to the trash, with their cards; links to them elsewhere become plain text. */
export function deleteNotes<N extends CuratorNote, C extends CuratorCard>(vault: CuratorVault<N, C>, ids: readonly string[]): { deleted: N[]; cards: number; unlinkedNotes: string[] } {
  const deleted: N[] = [];
  const unlinkedNotes: string[] = [];
  let cards = 0;
  for (const id of ids) {
    const n = vault.notes.get(id);
    if (!n) continue;
    vault.notes.delete(id);
    vault.trash.set(id, n);
    deleted.push(n);
    for (let i = vault.cards.length - 1; i >= 0; i--)
      if (vault.cards[i]!.noteId === id) {
        vault.cards.splice(i, 1);
        cards++;
      }
    const keys = linkKeysOf(n);
    for (const o of vault.notes.values()) {
      const [body, count] = rewriteLinks(o.body, keys, null);
      if (!count) continue;
      o.body = body;
      if (!unlinkedNotes.includes(o.id)) unlinkedNotes.push(o.id);
    }
  }
  return { deleted, cards, unlinkedNotes };
}

/** Give a note a new title (its file, and so its id, stays) and follow it in every link. */
export function renameNote<N extends CuratorNote, C extends CuratorCard>(vault: CuratorVault<N, C>, id: string, title: string): { from: string; relinkedNotes: string[] } {
  const n = vault.notes.get(id);
  if (!n) throw new Error(`Note not found: ${id}`);
  const from = n.title;
  const keys = new Set([linkKey(from)]);
  const relinkedNotes: string[] = [];
  for (const o of vault.notes.values()) {
    if (o === n) continue;
    const [body, count] = rewriteLinks(o.body, keys, title);
    if (!count) continue;
    o.body = body;
    relinkedNotes.push(o.id);
  }
  const heading = /^\s*#[ \t]+(.+?)[ \t]*(?=\r?\n|$)/.exec(n.body);
  if (heading && linkKey(heading[1] ?? "") === linkKey(from)) n.body = `# ${title}${n.body.slice(heading[0].length)}`;
  n.title = title;
  for (const c of vault.cards) if (c.noteId === id) c.noteTitle = title;
  return { from, relinkedNotes };
}

/** Make sure every pair of the given notes links both ways. Returns the links added, as [from, to] ids. */
export function linkNotes<N extends CuratorNote, C extends CuratorCard>(vault: CuratorVault<N, C>, ids: readonly string[]): [string, string][] {
  const ns = ids.map((id) => vault.notes.get(id)).filter((n): n is N => !!n);
  const added: [string, string][] = [];
  for (const a of ns)
    for (const b of ns) {
      if (a === b || linksTo(a.body, b)) continue;
      a.body = `${a.body.trimEnd()}\n\nSee also [[${b.title}]].`;
      added.push([a.id, b.id]);
    }
  return added;
}

/** Turn each `## section` of a note into a note of its own, leaving a list of links behind. */
export function splitNote<N extends CuratorNote, C extends CuratorCard>(vault: CuratorVault<N, C>, id: string): { created: N[]; linkedExisting: N[] } | null {
  const n = vault.notes.get(id);
  if (!n) throw new Error(`Note not found: ${id}`);
  const parts = n.body.split(/^##[ \t]+(.+?)[ \t]*$/m);
  if (parts.length < 5) return null; // intro + fewer than two sections
  const intro = (parts[0] ?? "").trimEnd();
  const created: N[] = [];
  const linkedExisting: N[] = [];
  const bullets: string[] = [];
  const taken = new Map([...vault.notes.values()].map((o) => [linkKey(o.title), o]));
  for (let i = 1; i + 1 < parts.length; i += 2) {
    const heading = (parts[i] ?? "").trim();
    const text = (parts[i + 1] ?? "").trim();
    const title = heading.charAt(0).toUpperCase() + heading.slice(1);
    const existing = taken.get(linkKey(title));
    if (existing) {
      linkedExisting.push(existing);
      bullets.push(`- [[${existing.title}]]`);
      continue;
    }
    const part = vault.create(n, { id: `concepts/${linkKey(title)}`, title, body: `${rewriteLinks(text, linkKeysOf(n), null)[0]}\n\nPart of [[${n.title}]].` });
    taken.set(linkKey(title), part);
    created.push(part);
    bullets.push(`- [[${title}]]`);
  }
  if (created.length === 0) return null;
  n.body = `${intro}\n\n## Parts\n\n${bullets.join("\n")}`;
  return { created, linkedExisting };
}

// ── One turn ─────────────────────────────────────────────────────────────────────────────

const HELP = [
  "I can reorganise the vault for you. For example:",
  "",
  "- **Merge** two notes about the same thing — *merge Julius Caesar (Wikipedia) into Julius Caesar*",
  "- **Find duplicates** — *find notes that overlap and suggest merges*",
  "- **Delete** a note (it goes to `.trash/`) — *delete this note*",
  "- **Retitle** a note and follow the change in every link — *retitle Virus to Viruses*",
  "- **Link** notes that belong together — *add links between ATP and Enzyme*",
  "- **Split** a long note into one note per section — *split Entropy*",
  "",
  "Open a note, or shift-click several in the graph, and I will treat them as *this note* / *these notes*.",
].join("\n");

/** Understand a request and carry it out on the vault. */
export function curatorTurn<N extends CuratorNote, C extends CuratorCard>(vault: CuratorVault<N, C>, text: string, context: readonly string[], pending: CuratorOp | null = null): CuratorResult {
  const op = parseCuratorRequest(text, vault.notes, context, pending);
  const base = { op, removed: [] as string[], redirects: {} as Record<string, string>, pending: null as CuratorOp | null };
  const ctxLine = context.filter((id) => vault.notes.has(id)).map((id) => `Reading ${file(id)}`);

  switch (op.type) {
    case "help":
      return { ...base, activity: [`Scanning ${plural(vault.notes.size, "note")}`], reply: HELP, changed: false };
    case "clarify":
      return { ...base, activity: ctxLine, reply: op.reply, changed: false };

    case "duplicates": {
      const groups = findDuplicates(vault.notes.values());
      const activity = [`Scanning ${plural(vault.notes.size, "note")}`, "Comparing titles and opening lines"];
      if (groups.length === 0) return { ...base, activity, reply: `I compared all ${vault.notes.size} notes and found no two that cover the same subject. Nothing to merge.`, changed: false };
      const lines = groups.map((g) => `- [[${g[0]!.title}]] and ${list(g.slice(1).map((n) => `[[${n.title}]]`))} — the same subject filed twice. I would keep [[${g[0]!.title}]].`);
      const first = groups[0]!;
      for (const n of first) activity.push(`Reading ${file(n.id)}`);
      return {
        ...base,
        activity,
        reply: `I found ${plural(groups.length, "pair")} of notes that overlap:\n\n${lines.join("\n")}\n\nNothing has been changed yet. Say **merge them** and I will fold ${groups.length === 1 ? "the second into the first" : "the first pair together"}, move the flashcards over and re-point the links.`,
        changed: false,
        pending: { type: "merge", keep: first[0]!.id, drop: first.slice(1).map((n) => n.id) },
      };
    }

    case "merge": {
      const keep = vault.notes.get(op.keep);
      const drops = op.drop.map((id) => vault.notes.get(id)).filter((n): n is N => !!n && n !== keep);
      if (!keep || drops.length === 0) return { ...base, activity: [], reply: "Those notes are no longer in the vault, so there is nothing to merge.", changed: false };
      const activity = [`Reading ${file(keep.id)}`, ...drops.map((d) => `Reading ${file(d.id)}`), `Editing ${file(keep.id)}`];
      const outcome = mergeNotes(vault, keep.id, drops.map((d) => d.id));
      for (const id of outcome.relinkedNotes) activity.push(`Editing ${file(id)} (re-pointing links)`);
      for (const d of drops) activity.push(`Moving ${file(d.id)} to .trash/`);
      const facts = [
        `the text of ${list(drops.map((d) => quote(d.title)))} is now a section at the end of the note`,
        outcome.cardsMoved || outcome.cardsDropped
          ? `${plural(outcome.cardsMoved, "flashcard")} moved over${outcome.cardsDropped ? `, and ${plural(outcome.cardsDropped, "duplicate card")} dropped` : ""}`
          : null,
        outcome.relinkedLinks ? `${plural(outcome.relinkedLinks, "link")} in ${list(outcome.relinkedNotes.map((id) => `[[${vault.notes.get(id)?.title ?? id}]]`))} now ${outcome.relinkedLinks === 1 ? "points" : "point"} at the merged note` : null,
        `${drops.length === 1 ? "the old file is" : "the old files are"} in \`.trash/\``,
      ].filter((f): f is string => !!f);
      return {
        ...base,
        activity,
        reply: `Merged ${list(drops.map((d) => quote(d.title)))} into [[${keep.title}]].\n\n${facts.map((f) => `- ${f.charAt(0).toUpperCase()}${f.slice(1)}.`).join("\n")}\n\nThe sources of both notes are kept on the merged one.`,
        changed: true,
        removed: drops.map((d) => d.id),
        redirects: Object.fromEntries(drops.map((d) => [d.id, keep.id])),
      };
    }

    case "delete": {
      const targets = op.ids.map((id) => vault.notes.get(id)).filter((n): n is N => !!n);
      if (targets.length === 0) return { ...base, activity: [], reply: "That note is no longer in the vault.", changed: false };
      const activity = targets.map((n) => `Reading ${file(n.id)}`);
      const res = deleteNotes(vault, targets.map((n) => n.id));
      for (const id of res.unlinkedNotes) activity.push(`Editing ${file(id)} (removing the link)`);
      for (const n of res.deleted) activity.push(`Moving ${file(n.id)} to .trash/`);
      const extra = [
        res.cards ? `${plural(res.cards, "flashcard")} went with ${res.deleted.length === 1 ? "it" : "them"}` : null,
        res.unlinkedNotes.length ? `${list(res.unlinkedNotes.map((id) => `[[${vault.notes.get(id)?.title ?? id}]]`))} mentioned ${res.deleted.length === 1 ? "it" : "them"}; the mention stays as plain text` : null,
      ].filter((f): f is string => !!f);
      return {
        ...base,
        activity,
        reply: `Moved ${list(res.deleted.map((n) => quote(n.title)))} to \`.trash/\`.${extra.length ? `\n\n${extra.map((f) => `- ${f.charAt(0).toUpperCase()}${f.slice(1)}.`).join("\n")}` : ""}\n\nTo undo, move the file back out of \`.trash/\`.`,
        changed: true,
        removed: res.deleted.map((n) => n.id),
      };
    }

    case "rename": {
      const n = vault.notes.get(op.id);
      if (!n) return { ...base, activity: [], reply: "That note is no longer in the vault.", changed: false };
      if (n.title === op.title) return { ...base, activity: [`Reading ${file(n.id)}`], reply: `[[${n.title}]] already has that title.`, changed: false };
      const res = renameNote(vault, op.id, op.title);
      const activity = [`Reading ${file(n.id)}`, `Editing ${file(n.id)}`, ...res.relinkedNotes.map((id) => `Editing ${file(id)} (updating the link)`)];
      return {
        ...base,
        activity,
        reply: `Retitled ${quote(res.from)} to [[${op.title}]].${res.relinkedNotes.length ? ` ${plural(res.relinkedNotes.length, "note")} linked to it by name; ${res.relinkedNotes.length === 1 ? "that link now uses" : "those links now use"} the new title.` : ""} The file keeps its name, so nothing else moved.`,
        changed: true,
      };
    }

    case "link": {
      const ns = op.ids.map((id) => vault.notes.get(id)).filter((n): n is N => !!n);
      if (ns.length < 2) return { ...base, activity: [], reply: "I need two notes that are still in the vault to link.", changed: false };
      const activity = ns.map((n) => `Reading ${file(n.id)}`);
      const added = linkNotes(vault, ns.map((n) => n.id));
      const names = list(ns.map((n) => `[[${n.title}]]`));
      if (added.length === 0) return { ...base, activity, reply: `${names} already link to each other in both directions. Nothing to add.`, changed: false };
      for (const id of new Set(added.map(([from]) => from))) activity.push(`Editing ${file(id)}`);
      return { ...base, activity, reply: `Added ${plural(added.length, "link")} between ${names}, as a “See also” line at the end of each note that was missing one.`, changed: true };
    }

    case "split": {
      const n = vault.notes.get(op.id);
      if (!n) return { ...base, activity: [], reply: "That note is no longer in the vault.", changed: false };
      const res = splitNote(vault, op.id);
      if (!res) return { ...base, activity: [`Reading ${file(n.id)}`], reply: `[[${n.title}]] has no sections to split along — it needs at least two \`##\` headings. Tell me how you would like it divided.`, changed: false };
      const activity = [`Reading ${file(n.id)}`, ...res.created.map((c) => `Writing ${file(c.id)}`), `Editing ${file(n.id)}`];
      return {
        ...base,
        activity,
        reply: `Split [[${n.title}]] into ${plural(res.created.length, "new note")}: ${list(res.created.map((c) => `[[${c.title}]]`))}.${res.linkedExisting.length ? ` ${list(res.linkedExisting.map((c) => `[[${c.title}]]`))} already existed, so I linked to ${res.linkedExisting.length === 1 ? "it" : "them"} instead.` : ""}\n\nThe original keeps its introduction and a list of links to the parts. Its flashcards stayed where they were.`,
        changed: true,
      };
    }
  }
}

/** A chat's title, taken from the user's first message. */
export function curatorTitle(firstMessage: string, max = 46): string {
  const flat = firstMessage.replace(/\[\[([^\]|]+\|)?([^\]]+)\]\]/g, "$2").replace(/\s+/g, " ").trim().replace(/[.!?]+$/, "");
  if (!flat) return "Graph chat";
  return flat.length > max ? `${flat.slice(0, max - 1).trimEnd()}…` : flat;
}
