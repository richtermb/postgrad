import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { sessionsOfKind } from "../curator";
import type { TutorMessage, TutorSession } from "../types";
import { createMockBackend } from "./backend";
import {
  baseKey,
  curatorTitle,
  curatorTurn,
  deleteNotes,
  findDuplicates,
  linkNotes,
  mentionedNotes,
  mergeNotes,
  parseCuratorRequest,
  renameNote,
  rewriteLinks,
  splitNote,
  type CuratorCard,
  type CuratorNote,
  type CuratorVault,
} from "./curator";

const note = (slug: string, title: string, body: string, extra: Partial<CuratorNote> = {}): CuratorNote => ({ id: `concepts/${slug}`, title, kind: "concept", tags: ["t"], body, ...extra });
const card = (noteId: string, n: number, question: string, noteTitle = ""): CuratorCard => ({ id: `${noteId}#${n}`, noteId, noteTitle, question });

function vault(): CuratorVault {
  const notes = new Map<string, CuratorNote>();
  for (const n of [
    note("hugo-chavez", "Hugo Chávez", "# Hugo Chávez\n\nPresident of [[Venezuela]] from 1999 to 2013. Founded the [[Bolivarian Revolution]].", {
      tags: ["politics"],
      sources: [{ title: "Hugo Chávez — Britannica", url: "https://britannica.com/chavez", capture: "cap1" }],
    }),
    note("hugo-chavez-wikipedia", "Hugo Chavez (Wikipedia)", "Venezuelan politician. See [[Hugo Chávez]] and [[Venezuela]]. Born in Sabaneta.", {
      tags: ["politics", "wikipedia"],
      sources: [{ title: "Hugo Chávez — Wikipedia", url: "https://en.wikipedia.org/wiki/Hugo_Ch%C3%A1vez", capture: "cap2" }],
    }),
    note("venezuela", "Venezuela", "A country in South America. Led by [[Hugo Chavez (Wikipedia)|Chávez]] and before that others. Also [[hugo-chavez-wikipedia]]."),
    note("bolivarian-revolution", "Bolivarian Revolution", "Started by [[Hugo Chavez (Wikipedia)]]. Named for [[Simón Bolívar]]."),
    note("petroleum", "Petroleum", "## Extraction\n\nDrilling.\n\n## Refining\n\nCracking, used in [[Venezuela]].\n\n## Venezuela\n\nBig reserves."),
  ])
    notes.set(n.id, n);
  const cards = [
    card("concepts/hugo-chavez", 1, "When did Chávez take office?", "Hugo Chávez"),
    card("concepts/hugo-chavez-wikipedia", 1, "when did  Chávez take office?", "Hugo Chavez (Wikipedia)"),
    card("concepts/hugo-chavez-wikipedia", 2, "Where was Chávez born?", "Hugo Chavez (Wikipedia)"),
    card("concepts/venezuela", 1, "Where is Venezuela?", "Venezuela"),
  ];
  const v: CuratorVault = {
    notes,
    cards,
    trash: new Map(),
    create(from, { id, title, body }) {
      const n: CuratorNote = { id, title, body, kind: "concept", tags: [...from.tags] };
      notes.set(id, n);
      return n;
    },
  };
  return v;
}

const KEEP = "concepts/hugo-chavez";
const DUPE = "concepts/hugo-chavez-wikipedia";

describe("mock curator: finding notes", () => {
  it("finds the notes a request names, longest title first, ignoring accents and case", () => {
    const v = vault();
    const names = (t: string) => mentionedNotes(t, v.notes.values()).map((n) => n.title);
    expect(names("merge hugo chavez (wikipedia) into Hugo Chávez")).toEqual(["Hugo Chavez (Wikipedia)", "Hugo Chávez"]);
    expect(names("Delete [[Venezuela]] please")).toEqual(["Venezuela"]);
    expect(names("the bolivarian revolution note")).toEqual(["Bolivarian Revolution"]);
    expect(names("venezuelan oil")).toEqual([]); // whole words only
    expect(names("nothing here")).toEqual([]);
  });

  it("groups notes filed twice under variants of one title", () => {
    expect(baseKey("Hugo Chavez (Wikipedia)")).toBe(baseKey("Hugo Chávez"));
    expect(baseKey("Entropy — Wikipedia")).toBe("entropy");
    expect(baseKey("Shannon entropy")).not.toBe(baseKey("Entropy"));
    const groups = findDuplicates(vault().notes.values());
    expect(groups.map((g) => g.map((n) => n.id))).toEqual([[KEEP, DUPE]]); // the plain title is the one to keep
  });
});

describe("mock curator: understanding requests", () => {
  const parse = (text: string, context: string[] = []) => parseCuratorRequest(text, vault().notes, context);

  it("merge: named notes, 'into', the twin of a single named note, or the notes in context", () => {
    expect(parse("Merge Hugo Chavez (Wikipedia) and Hugo Chávez")).toEqual({ type: "merge", keep: KEEP, drop: [DUPE] });
    expect(parse("merge Hugo Chávez into Hugo Chavez (Wikipedia)")).toEqual({ type: "merge", keep: DUPE, drop: [KEEP] });
    expect(parse("Merge the two notes about Hugo Chávez")).toEqual({ type: "merge", keep: KEEP, drop: [DUPE] });
    expect(parse("merge these", [DUPE, KEEP])).toEqual({ type: "merge", keep: KEEP, drop: [DUPE] });
    expect(parse("merge this with its duplicate", [DUPE])).toEqual({ type: "merge", keep: KEEP, drop: [DUPE] });
    expect(parse("Merge [[Venezuela]] and [[Petroleum]] into one note.")).toEqual({ type: "merge", keep: "concepts/venezuela", drop: ["concepts/petroleum"] });
    expect(parse("merge").type).toBe("clarify");
    expect(parse("merge Venezuela").type).toBe("clarify");
  });

  it("delete, retitle, link, split, duplicates, and a fallback", () => {
    expect(parse("Delete this note", ["concepts/petroleum"])).toEqual({ type: "delete", ids: ["concepts/petroleum"] });
    expect(parse("delete Venezuela and Petroleum", [KEEP])).toEqual({ type: "delete", ids: ["concepts/venezuela", "concepts/petroleum"] });
    expect(parse("delete it").type).toBe("clarify");
    expect(parse('Retitle Petroleum to "Crude oil".')).toEqual({ type: "rename", id: "concepts/petroleum", title: "Crude oil" });
    expect(parse("rename this to Oil", ["concepts/petroleum"])).toEqual({ type: "rename", id: "concepts/petroleum", title: "Oil" });
    expect(parse("Retitle [[Petroleum]] to ").type).toBe("clarify");
    expect(parse("rename Petroleum to Venezuela").type).toBe("clarify"); // the title is taken
    expect(parse("Add links between Petroleum and Bolivarian Revolution")).toEqual({ type: "link", ids: ["concepts/petroleum", "concepts/bolivarian-revolution"] });
    expect(parse("link these", ["concepts/petroleum", KEEP])).toEqual({ type: "link", ids: ["concepts/petroleum", KEEP] });
    expect(parse("Split Petroleum into one note per section")).toEqual({ type: "split", id: "concepts/petroleum" });
    expect(parse("Find notes that overlap and suggest merges.")).toEqual({ type: "duplicates" });
    expect(parse("are there any duplicates?")).toEqual({ type: "duplicates" });
    expect(parse("what can you do?")).toEqual({ type: "help" });
  });

  it("carries out a proposal on 'merge them' or 'yes'", () => {
    const pending = { type: "merge" as const, keep: KEEP, drop: [DUPE] };
    expect(parseCuratorRequest("merge them", vault().notes, [], pending)).toBe(pending);
    expect(parseCuratorRequest("Yes, go ahead", vault().notes, [], pending)).toBe(pending);
    expect(parseCuratorRequest("delete Petroleum", vault().notes, [], pending)).toEqual({ type: "delete", ids: ["concepts/petroleum"] });
  });
});

describe("mock curator: operations on the vault", () => {
  it("rewrites wikilinks by title, alias, heading and file name", () => {
    const keys = new Set(["hugo-chavez-wikipedia"]);
    expect(rewriteLinks("a [[Hugo Chavez (Wikipedia)]] b [[hugo-chavez-wikipedia|him]] c [[Hugo Chavez (Wikipedia)#Early life]] d [[Other]]", keys, "Hugo Chávez")).toEqual([
      "a [[Hugo Chávez]] b [[Hugo Chávez|him]] c [[Hugo Chávez]] d [[Other]]",
      3,
    ]);
    expect(rewriteLinks("by [[Hugo Chavez (Wikipedia)|Chávez]] and [[concepts/hugo-chavez-wikipedia]]", new Set(["hugo-chavez-wikipedia", "concepts/hugo-chavez-wikipedia"]), null)).toEqual(["by Chávez and hugo-chavez-wikipedia", 2]);
    expect(rewriteLinks("no links", keys, "X")).toEqual(["no links", 0]);
  });

  it("merge removes the duplicate, re-points every link to it, and unions cards, tags and sources", () => {
    const v = vault();
    const out = mergeNotes(v, KEEP, [DUPE]);

    // One node fewer; the duplicate is in the trash, not destroyed.
    expect(v.notes.has(DUPE)).toBe(false);
    expect(v.notes.size).toBe(4);
    expect(v.trash.get(DUPE)?.title).toBe("Hugo Chavez (Wikipedia)");

    // Links elsewhere now point at the kept note, keeping their labels.
    expect(v.notes.get("concepts/venezuela")!.body).toBe("A country in South America. Led by [[Hugo Chávez|Chávez]] and before that others. Also [[Hugo Chávez]].");
    expect(v.notes.get("concepts/bolivarian-revolution")!.body).toBe("Started by [[Hugo Chávez]]. Named for [[Simón Bolívar]].");
    expect(out.relinkedNotes.sort()).toEqual(["concepts/bolivarian-revolution", "concepts/venezuela"]);
    expect(out.relinkedLinks).toBe(3);
    for (const n of v.notes.values()) expect(n.body, n.id).not.toMatch(/\[\[[^\]]*wikipedia[^\]]*\]\]/i);

    // The text came over, and the merged note does not link to itself.
    const keep = v.notes.get(KEEP)!;
    expect(keep.body).toContain("## Merged from “Hugo Chavez (Wikipedia)”");
    expect(keep.body).toContain("Born in Sabaneta.");
    expect(keep.body).toContain("See Hugo Chávez and [[Venezuela]]");
    expect(keep.body).not.toContain("[[Hugo Chávez]]");

    // Cards: the identical question is kept once, the other moves over.
    expect(out).toMatchObject({ cardsMoved: 1, cardsDropped: 1 });
    expect(v.cards.filter((c) => c.noteId === KEEP).map((c) => c.question)).toEqual(["When did Chávez take office?", "Where was Chávez born?"]);
    expect(v.cards.every((c) => c.noteId !== DUPE)).toBe(true);
    expect(v.cards.find((c) => c.question === "Where was Chávez born?")?.noteTitle).toBe("Hugo Chávez");
    expect(v.cards).toHaveLength(3);

    expect(keep.tags).toEqual(["politics", "wikipedia"]);
    expect(keep.sources?.map((s) => s.capture)).toEqual(["cap1", "cap2"]);
  });

  it("merging the other way round keeps the other note", () => {
    const v = vault();
    mergeNotes(v, DUPE, [KEEP]);
    expect([...v.notes.keys()]).not.toContain(KEEP);
    expect(v.notes.get(DUPE)!.body).toContain("## Merged from “Hugo Chávez”");
    expect(v.cards.filter((c) => c.noteId === DUPE)).toHaveLength(2);
  });

  it("delete moves a note and its cards to the trash and leaves plain text where it was linked", () => {
    const v = vault();
    const res = deleteNotes(v, ["concepts/venezuela", "concepts/missing"]);
    expect(res.deleted.map((n) => n.id)).toEqual(["concepts/venezuela"]);
    expect(res.cards).toBe(1);
    expect(v.notes.has("concepts/venezuela")).toBe(false);
    expect(v.trash.has("concepts/venezuela")).toBe(true);
    expect(v.notes.get(KEEP)!.body).toContain("President of Venezuela from 1999");
    expect(res.unlinkedNotes.sort()).toEqual([KEEP, DUPE, "concepts/petroleum"].sort());
  });

  it("retitle keeps the file, changes the heading and follows the title in links and cards", () => {
    const v = vault();
    const res = renameNote(v, KEEP, "Hugo Rafael Chávez");
    expect(res.from).toBe("Hugo Chávez");
    const n = v.notes.get(KEEP)!;
    expect(n.title).toBe("Hugo Rafael Chávez");
    expect(n.body.startsWith("# Hugo Rafael Chávez\n")).toBe(true);
    expect(v.notes.get(DUPE)!.body).toContain("See [[Hugo Rafael Chávez]] and");
    expect(res.relinkedNotes).toEqual([DUPE]);
    expect(v.cards.find((c) => c.noteId === KEEP)?.noteTitle).toBe("Hugo Rafael Chávez");
  });

  it("link adds only the missing directions", () => {
    const v = vault();
    // Venezuela → Bolivarian Revolution is missing, and so is the way back.
    expect(linkNotes(v, ["concepts/venezuela", "concepts/bolivarian-revolution"])).toEqual([
      ["concepts/venezuela", "concepts/bolivarian-revolution"],
      ["concepts/bolivarian-revolution", "concepts/venezuela"],
    ]);
    expect(v.notes.get("concepts/venezuela")!.body.endsWith("See also [[Bolivarian Revolution]].")).toBe(true);
    expect(linkNotes(v, ["concepts/venezuela", "concepts/bolivarian-revolution"])).toEqual([]);
    // Petroleum already links to Venezuela: only the way back is added.
    expect(linkNotes(v, ["concepts/petroleum", "concepts/venezuela"])).toEqual([["concepts/venezuela", "concepts/petroleum"]]);
  });

  it("split makes a note per section and links to a note that already has that title", () => {
    const v = vault();
    const res = splitNote(v, "concepts/petroleum")!;
    expect(res.created.map((n) => n.id)).toEqual(["concepts/extraction", "concepts/refining"]);
    expect(res.linkedExisting.map((n) => n.id)).toEqual(["concepts/venezuela"]);
    expect(v.notes.get("concepts/refining")!.body).toBe("Cracking, used in [[Venezuela]].\n\nPart of [[Petroleum]].");
    expect(v.notes.get("concepts/petroleum")!.body).toBe("\n\n## Parts\n\n- [[Extraction]]\n- [[Refining]]\n- [[Venezuela]]");
    expect(splitNote(v, KEEP)).toBeNull(); // nothing to split along
  });
});

describe("mock curator: a turn", () => {
  it("reports what it did, in activity lines and a reply that links the surviving note", () => {
    const v = vault();
    const r = curatorTurn(v, "merge these", [DUPE, KEEP]);
    expect(r.changed).toBe(true);
    expect(r.removed).toEqual([DUPE]);
    expect(r.redirects).toEqual({ [DUPE]: KEEP });
    expect(r.activity).toEqual([
      "Reading concepts/hugo-chavez.md",
      "Reading concepts/hugo-chavez-wikipedia.md",
      "Editing concepts/hugo-chavez.md",
      "Editing concepts/venezuela.md (re-pointing links)",
      "Editing concepts/bolivarian-revolution.md (re-pointing links)",
      "Moving concepts/hugo-chavez-wikipedia.md to .trash/",
    ]);
    expect(r.reply).toContain("Merged “Hugo Chavez (Wikipedia)” into [[Hugo Chávez]].");
    expect(r.reply).toContain("3 links in [[Venezuela]] and [[Bolivarian Revolution]] now point at the merged note");
    expect(r.reply).not.toContain("[[Hugo Chavez (Wikipedia)]]"); // no link to a note that is gone
  });

  it("'find duplicates' changes nothing and proposes a merge that 'merge them' carries out", () => {
    const v = vault();
    const found = curatorTurn(v, "Find notes that overlap and suggest merges", []);
    expect(found.changed).toBe(false);
    expect(v.notes.size).toBe(5);
    expect(found.reply).toContain("[[Hugo Chávez]] and [[Hugo Chavez (Wikipedia)]]");
    expect(found.pending).toEqual({ type: "merge", keep: KEEP, drop: [DUPE] });
    const done = curatorTurn(v, "merge them", [], found.pending);
    expect(done.changed).toBe(true);
    expect(v.notes.has(DUPE)).toBe(false);
    expect(curatorTurn(v, "find duplicates", []).reply).toMatch(/no two that cover the same subject/);
  });

  it("delete, retitle, link and the fallback all answer; only real edits count as changes", () => {
    const v = vault();
    const del = curatorTurn(v, "Delete this note", ["concepts/petroleum"]);
    expect(del).toMatchObject({ changed: true, removed: ["concepts/petroleum"], redirects: {} });
    expect(del.reply).toContain("Moved “Petroleum” to `.trash/`");
    expect(curatorTurn(v, "Delete this note", ["concepts/petroleum"])).toMatchObject({ changed: false, op: { type: "clarify" } });

    const ren = curatorTurn(v, "Retitle Venezuela to Bolivarian Republic of Venezuela", []);
    expect(ren.changed).toBe(true);
    expect(ren.reply).toContain("[[Bolivarian Republic of Venezuela]]");
    expect(v.notes.get(KEEP)!.body).toContain("[[Bolivarian Republic of Venezuela]]");

    expect(curatorTurn(v, "link Hugo Chávez and Bolivarian Revolution", []).changed).toBe(true);
    expect(curatorTurn(v, "link Hugo Chávez and Bolivarian Revolution", [])).toMatchObject({ changed: false });

    const help = curatorTurn(v, "hello there", []);
    expect(help).toMatchObject({ changed: false, op: { type: "help" } });
    expect(help.reply).toMatch(/Merge/);
  });

  it("titles a chat from its first message", () => {
    expect(curatorTitle("Merge [[Hugo Chávez]] and [[Hugo Chavez (Wikipedia)|the other one]] into one note.")).toBe("Merge Hugo Chávez and the other one into one…");
    expect(curatorTitle("  Delete this note. ")).toBe("Delete this note");
    expect(curatorTitle("   ")).toBe("Graph chat");
  });
});

describe("mock backend: graph chat", () => {
  beforeEach(() => vi.useFakeTimers({ now: new Date(2026, 11, 27, 15, 0, 0) }));
  afterEach(() => vi.useRealTimers());

  const JC = "concepts/julius-caesar";
  const JCW = "concepts/julius-caesar-wikipedia";

  async function flush<T>(p: Promise<T>): Promise<T> {
    await vi.runAllTimersAsync();
    return p;
  }

  function watch(api: ReturnType<typeof createMockBackend>) {
    const seen = { sessions: [] as TutorSession[], messages: [] as TutorMessage[], activity: [] as string[], deltas: 0, vault: 0, order: [] as string[] };
    api.on("tutor:session", (s) => (seen.sessions.push(s), seen.order.push(`session:${s.status}`)));
    api.on("tutor:message", (m) => (seen.messages.push(m.message), seen.order.push(`message:${m.message.role}`)));
    api.on("tutor:activity", (a) => (seen.activity.push(a.line), seen.order.push("activity")));
    api.on("tutor:delta", () => seen.deltas++);
    api.on("vault:changed", () => (seen.vault++, seen.order.push("vault")));
    return seen;
  }

  it("seeds a near-duplicate pair, captures in every state, and provenance on the notes", async () => {
    const api = createMockBackend({ speed: 0 });
    const g = await api.getGraph();
    expect(g.nodes.filter((n) => n.title.startsWith("Julius Caesar")).map((n) => n.id).sort()).toEqual([JC, JCW]);
    expect(g.nodes.some((n) => n.kind === "source" || n.id.startsWith("sources/"))).toBe(false);

    const caps = await api.listCaptures();
    expect(new Set(caps.map((c) => c.status))).toEqual(new Set(["pending", "failed", "processed"]));
    const untitled = caps.filter((c) => c.title === "");
    expect(untitled.map((c) => [c.status, c.app, c.url])).toEqual([["pending", "", null]]);
    for (const c of caps) expect(c.notes.length > 0, c.title).toBe(c.status === "processed");
    const dupeCapture = caps.find((c) => c.title === "Julius Caesar (Wikipedia)")!;
    expect(dupeCapture.notes).toEqual([JCW]);

    const dupe = await api.getNote(JCW);
    expect(dupe.sources).toEqual([{ title: "Julius Caesar — Wikipedia", url: "https://en.wikipedia.org/wiki/Julius_Caesar", capture: dupeCapture.id }]);
    expect((await api.getNote(JC)).sources).toEqual([{ title: "Crisis of the Roman Republic — Wikipedia", url: "https://en.wikipedia.org/wiki/Crisis_of_the_Roman_Republic", capture: null }]);
    // A document source has no URL.
    expect((await api.getNote("concepts/crispr")).sources[0]).toMatchObject({ title: "The new frontier of genome engineering with CRISPR-Cas9", url: null });
  });

  it("the legacy scenario still serves notes of kind 'source'", async () => {
    const api = createMockBackend({ scenario: "legacy", speed: 0 });
    const g = await api.getGraph();
    expect(g.nodes.filter((n) => n.kind === "source")).toHaveLength(9);
    expect((await api.getNote("concepts/entropy")).sources).toEqual([]);
    expect((await api.getNote("sources/entropy-wikipedia")).kind).toBe("source");
  });

  it("lists curator chats separately from tutor sessions, and starts one idle with no first message", async () => {
    const api = createMockBackend({ speed: 0 });
    const seen = watch(api);
    const before = await api.tutorListSessions();
    expect(sessionsOfKind(before, "tutor")).toHaveLength(2);
    expect(sessionsOfKind(before, "curator").map((s) => s.title)).toEqual(["Add links between ATP and Gibbs free energy"]);

    const chat = await api.tutorStart({ kind: "curator", topic: null, noteIds: [], targetLevel: null });
    expect(chat).toMatchObject({ kind: "curator", status: "idle", title: "Graph chat", skills: [], noteIds: [], completed: false });
    expect((await api.tutorGetSession(chat.id)).messages).toEqual([]);
    await vi.runAllTimersAsync();
    expect(seen.order).toEqual([]); // nothing happens until the user asks
    expect(sessionsOfKind(await api.tutorListSessions(), "curator")).toHaveLength(2);
    expect(sessionsOfKind(await api.tutorListSessions(), "tutor")).toHaveLength(2);
    // A tutor session is unaffected by the new argument.
    const tutor = await flush(api.tutorStart({ kind: "tutor", topic: "Tides", noteIds: [], targetLevel: null }));
    expect(tutor).toMatchObject({ kind: "tutor", status: "thinking" });
  });

  it("a merge really removes the node, re-points links, unions cards, and tells the UI", async () => {
    const api = createMockBackend({ speed: 0.01 });
    const seen = watch(api);
    const before = await flush(api.getGraph());
    const cardsBefore = (await flush(api.getReviewStats())).totalCards;
    expect((await flush(api.getNote("concepts/principate"))).links.map((l) => l.id)).toContain(JCW);

    const chat = await flush(api.tutorStart({ kind: "curator", topic: null, noteIds: [], targetLevel: null }));
    const sent = await flush(api.tutorSend(chat.id, "Merge these two notes", [JCW, JC]));
    expect(sent.role).toBe("user");
    await vi.runAllTimersAsync();

    // Events, in order: the user's message, thinking, activity, the reply, idle, then vault:changed.
    expect(seen.order[0]).toBe("message:user");
    expect(seen.order[1]).toBe("session:thinking");
    expect(seen.order.slice(-3)).toEqual(["message:tutor", "session:idle", "vault"]);
    expect(seen.order.indexOf("activity")).toBeLessThan(seen.order.indexOf("message:tutor"));
    expect(seen.activity).toContain("Editing concepts/principate.md (re-pointing links)");
    expect(seen.activity.at(-1)).toBe("Moving concepts/julius-caesar-wikipedia.md to .trash/");
    expect(seen.deltas).toBeGreaterThan(5);
    expect(seen.vault).toBe(1);
    expect(seen.messages.at(-1)?.text).toContain("into [[Julius Caesar]]");
    expect(seen.sessions.at(-1)).toMatchObject({ status: "idle", title: "Merge these two notes" });

    const after = await flush(api.getGraph());
    expect(after.nodes.length).toBe(before.nodes.length - 1);
    expect(after.nodes.some((n) => n.id === JCW)).toBe(false);
    for (const e of after.edges) expect(e.source !== JCW && e.target !== JCW).toBe(true);
    await expect(api.getNote(JCW)).rejects.toThrow(/not found/i);

    const principate = await flush(api.getNote("concepts/principate"));
    expect(principate.links.map((l) => l.id)).toContain(JC);
    expect(principate.markdown).toContain("[[Julius Caesar]]");
    expect(principate.markdown).not.toContain("(Wikipedia)");

    const merged = await flush(api.getNote(JC));
    expect(merged.markdown).toContain("## Merged from “Julius Caesar (Wikipedia)”");
    expect(merged.backlinks.map((b) => b.id)).toContain("concepts/principate");
    expect(merged.links.map((l) => l.id)).not.toContain(JC);
    // Three cards + two, one of them a duplicate question.
    expect(merged.cards.map((c) => c.question)).toHaveLength(4);
    expect(merged.cards.filter((c) => c.question.startsWith("On what date"))).toHaveLength(1);
    expect((await flush(api.getReviewStats())).totalCards).toBe(cardsBefore - 1);
    expect(merged.sources.map((s) => s.title)).toEqual(["Crisis of the Roman Republic — Wikipedia", "Julius Caesar — Wikipedia"]);
    // The capture that produced the duplicate now points at the merged note.
    expect((await flush(api.listCaptures())).find((c) => c.title === "Julius Caesar (Wikipedia)")?.notes).toEqual([JC]);
    expect(merged.mastery).toBe(4); // tutor mastery of the kept note is untouched
  });

  it("deletes to the trash, retitles and links through the chat", async () => {
    const api = createMockBackend({ speed: 0 });
    const chat = await api.tutorStart({ kind: "curator", topic: null, noteIds: [], targetLevel: null });
    const ask = async (text: string, ctx: string[] = []) => {
      await api.tutorSend(chat.id, text, ctx);
      await vi.runAllTimersAsync();
      return (await api.tutorGetSession(chat.id)).messages.at(-1)!.text;
    };
    const n = (await api.getGraph()).nodes.length;

    expect(await ask("Delete this note", ["concepts/heat-death-of-the-universe"])).toContain("Moved “Heat death of the universe” to `.trash/`");
    expect((await api.getGraph()).nodes.length).toBe(n - 1);
    expect((await api.getNote("concepts/entropy")).markdown).toContain("the far-future Heat death of the universe.");

    expect(await ask("Retitle Virus to Viruses")).toContain("[[Viruses]]");
    expect((await api.getNote("concepts/virus")).title).toBe("Viruses");
    expect((await api.getNote("concepts/crispr")).links.map((l) => l.title)).toContain("Viruses");
    expect((await api.searchNotes("Viruses"))[0]?.id).toBe("concepts/virus");

    expect(await ask("Add links between Hannibal and Entropy")).toMatch(/Added 2 links/);
    expect((await api.getNote("concepts/hannibal")).links.map((l) => l.id)).toContain("concepts/entropy");

    expect(await ask("what's the weather")).toContain("I can reorganise the vault");
    const session = (await api.tutorGetSession(chat.id)).session;
    expect(session.title).toBe("Delete this note"); // from the first message only
    expect((await api.tutorGetSession(chat.id)).messages.filter((m) => m.role === "user")).toHaveLength(4);
  });

  it("rejects a curator turn while an ingest run or another curator turn is active, and the other way round", async () => {
    const api = createMockBackend({ speed: 1 });
    const seen = watch(api);
    const a = await flush(api.tutorStart({ kind: "curator", topic: null, noteIds: [], targetLevel: null }));
    const b = await flush(api.tutorStart({ kind: "curator", topic: null, noteIds: [], targetLevel: null }));

    const run = api.processInbox();
    await vi.advanceTimersByTimeAsync(200);
    await run;
    const busy = expect(api.tutorSend(a.id, "Delete this note", ["concepts/dna"])).rejects.toThrow(/busy processing your inbox/);
    await vi.advanceTimersByTimeAsync(100);
    await busy;
    // The rejected message is not recorded and nothing started.
    expect(seen.order.filter((o) => o.startsWith("message") || o.startsWith("session"))).toEqual([]);
    const cancel = api.cancelAgentRun();
    await vi.runAllTimersAsync();
    await cancel;

    const first = api.tutorSend(a.id, "find duplicates", []);
    await vi.advanceTimersByTimeAsync(100);
    await first;
    const second = expect(api.tutorSend(b.id, "find duplicates", [])).rejects.toThrow(/Another graph chat is editing/);
    const same = expect(api.tutorSend(a.id, "again", [])).rejects.toThrow(/still working/);
    const ingest = expect(api.processInbox()).rejects.toThrow(/graph chat is editing your vault/);
    await vi.advanceTimersByTimeAsync(100);
    await Promise.all([second, same, ingest]);
    await vi.runAllTimersAsync();
    expect(seen.messages.at(-1)?.text).toContain("[[Julius Caesar]] and [[Julius Caesar (Wikipedia)]]");
    // A tutor session is not blocked by any of this.
    const tutor = await flush(api.tutorStart({ kind: "tutor", topic: "Tides", noteIds: [], targetLevel: null }));
    await flush(api.tutorSend(tutor.id, "I don't know", []));
  });

  it("stopping a turn leaves no reply; a failed turn can be retried without repeating the message", async () => {
    const api = createMockBackend({ speed: 1 });
    const chat = await flush(api.tutorStart({ kind: "curator", topic: null, noteIds: [], targetLevel: null }));
    const p = api.tutorSend(chat.id, "what can you do", []);
    await vi.advanceTimersByTimeAsync(300);
    await p;
    const c = api.tutorCancel(chat.id);
    await vi.runAllTimersAsync();
    await c;
    const stopped = await flush(api.tutorGetSession(chat.id));
    expect(stopped.session.status).toBe("idle");
    expect(stopped.messages.map((m) => m.role)).toEqual(["user"]);

    const failing = createMockBackend({ scenario: "tutor-fail", speed: 0 });
    const f = await failing.tutorStart({ kind: "curator", topic: null, noteIds: [], targetLevel: null });
    await failing.tutorSend(f.id, "find duplicates", []);
    await vi.runAllTimersAsync();
    expect((await failing.tutorGetSession(f.id)).session).toMatchObject({ status: "failed" });
    await failing.tutorSend(f.id, "find duplicates", []);
    await vi.runAllTimersAsync();
    const retried = await failing.tutorGetSession(f.id);
    expect(retried.session.status).toBe("idle");
    expect(retried.messages.map((m) => m.role)).toEqual(["user", "tutor"]);
  });

  it("processing a capture titles it and records the notes it produced", async () => {
    const api = createMockBackend({ speed: 0 });
    const untitled = (await api.listCaptures()).find((c) => c.title === "")!;
    await api.processInbox();
    await vi.runAllTimersAsync();
    const caps = await api.listCaptures();
    const done = caps.find((c) => c.id === untitled.id)!;
    expect(done.status).toBe("processed");
    expect(done.title).toBe("Citric acid cycle"); // written by the agent
    expect(done.notes[0]).toBe("concepts/citric-acid-cycle");
    const kolmogorov = caps.find((c) => c.url?.endsWith("Kolmogorov_complexity"))!;
    expect(kolmogorov.title).toBe("Kolmogorov complexity");
    expect(kolmogorov.notes).toEqual(["concepts/kolmogorov-complexity", "concepts/shannon-entropy"]);
    const written = await api.getNote("concepts/kolmogorov-complexity");
    expect(written.sources).toEqual([{ title: "Kolmogorov complexity — Wikipedia", url: "https://en.wikipedia.org/wiki/Kolmogorov_complexity", capture: kolmogorov.id }]);
    expect((await api.getNote("concepts/citric-acid-cycle")).sources).toEqual([{ title: "Citric acid cycle", url: null, capture: untitled.id }]);
  });
});
