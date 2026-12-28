import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { sessionsOfKind } from "../curator";
import type { TutorMessage, TutorSession } from "../types";
import { createMockBackend } from "./backend";
import { createTutorState, judge, parseCommand, streamChunks, tutorCompleted, tutorOverall, tutorSkills, tutorTurn, type MockTutorState, type SkillSeed } from "./tutor";

const seeds = (n: number): SkillSeed[] =>
  Array.from({ length: n }, (_, i) => ({
    name: `Skill ${i + 1}`,
    note: `concepts/skill-${i + 1}`,
    bank: [
      { q: `Question ${i + 1}a?`, ref: `The mitochondrion produces energy through oxidative phosphorylation number ${i + 1}.` },
      { q: `Question ${i + 1}b?`, ref: `Membrane gradients drive synthesis in case ${i + 1}.` },
    ],
  }));
const STRONG = "The mitochondrion produces energy through oxidative phosphorylation, and membrane gradients drive synthesis.";
const levels = (s: MockTutorState) => s.skills.map((k) => k.level);
const open = (n = 5, target: number | null = null) => tutorTurn(createTutorState("Cells", seeds(n), target), null);

describe("mock tutor: judging answers and commands", () => {
  const qa = { q: "What does entropy count?", ref: "The number of microscopic arrangements consistent with a macrostate." };
  it("tells apart 'I don't know', a partial attempt and a substantive answer", () => {
    for (const a of ["", "I don't know", "no idea", "not sure", "idk", "?", "Pass.", "I do not remember", "hmm"]) expect(judge(a, qa), a).toBe("weak");
    expect(judge("Something about disorder, I think.", qa)).toBe("partial");
    expect(judge("How many microscopic arrangements fit.", qa)).toBe("strong"); // shares the key terms
    expect(judge("It is a measure of how spread out the energy of a system is among all of the ways it could possibly be shared.", qa)).toBe("strong");
    expect(judge("Roughly two words more", { q: "?", ref: null })).toBe("partial");
  });

  it("recognises the four quick commands and nothing else", () => {
    expect(parseCommand("Show progress")).toBe("progress");
    expect(parseCommand("  harder! ")).toBe("harder");
    expect(parseCommand("Easier")).toBe("easier");
    expect(parseCommand("Just tell me.")).toBe("tell");
    expect(parseCommand("It gets harder to compress")).toBeNull();
    expect(parseCommand("Begin the session.")).toBeNull();
  });
});

describe("mock tutor: state machine", () => {
  it("pads short topics to at least four subskills and caps long ones at ten", () => {
    expect(createTutorState("Tides", [], null).skills.length).toBeGreaterThanOrEqual(4);
    expect(createTutorState("Tides", seeds(2), null).skills).toHaveLength(4);
    expect(createTutorState("Tides", seeds(14), null).skills).toHaveLength(10);
    expect(createTutorState("Tides", seeds(5), null).targetLevel).toBe(4);
    expect(createTutorState("Tides", seeds(5), 5).targetLevel).toBe(5);
  });

  it("opens with a diagnostic of 3–5 questions, asked one at a time", () => {
    for (const [n, count] of [[4, 3], [6, 4], [9, 5]] as const) {
      const { state, reply } = open(n);
      expect(state.phase).toBe("diagnostic");
      expect(state.diagnostic).toHaveLength(count);
      expect(reply).toContain(`Diagnostic 1 of ${count}`);
      expect(reply.match(/\?/g)).toHaveLength(1); // exactly one question
      expect(levels(state).every((l) => l === 0)).toBe(true);
      expect(tutorSkills(state).filter((k) => k.focus)).toHaveLength(1);
    }
  });

  it("places subskills from the diagnostic: nothing for 'I don't know', more for a real answer", () => {
    let { state } = open(5);
    const order = state.diagnostic;
    let reply = "";
    for (const answer of [STRONG, "A partial stab at it.", "I don't know"]) ({ state, reply } = tutorTurn(state, answer));
    expect(state.phase).toBe("teaching");
    expect(state.skills[order[0]!]!.level).toBe(3);
    expect(state.skills[order[1]!]!.level).toBe(2);
    expect(state.skills[order[2]!]!.level).toBe(1);
    expect(reply).toContain("That's the diagnostic");
    // It starts teaching the weakest subskill, and marks it as the focus.
    const focus = tutorSkills(state).findIndex((k) => k.focus);
    expect(state.skills[focus]!.level).toBe(Math.min(...levels(state)));
  });

  const afterDiagnostic = (answers = [STRONG, STRONG, STRONG]) => {
    let { state } = open(5);
    for (const a of answers) ({ state } = tutorTurn(state, a));
    return state;
  };

  it("raises a level only for a substantive answer, and steps down to a smaller question for a weak one", () => {
    const state = afterDiagnostic();
    const i = state.pending!.skill;
    const before = state.skills[i]!.level;
    const weak = tutorTurn(state, "I don't know");
    expect(weak.state.skills[i]!.level).toBe(before);
    expect(weak.state.pending!.skill).toBe(i); // same subskill, smaller step
    expect(weak.state.pending!.nudged).toBe(true);
    expect(weak.reply).toMatch(/smaller/);
    const strong = tutorTurn(state, STRONG);
    expect(strong.state.skills[i]!.level).toBe(before + 1);
    expect(strong.reply).toContain(`level ${before + 1}`);
    // The input state is never mutated.
    expect(state.skills[i]!.level).toBe(before);
  });

  it("re-tests an earlier subskill without warning and lowers it after a failed review", () => {
    let state = afterDiagnostic();
    let review: MockTutorState | null = null;
    for (let i = 0; i < 12 && !review; i++) {
      ({ state } = tutorTurn(state, STRONG));
      if (state.pending?.kind === "review") review = state;
    }
    expect(review).not.toBeNull();
    const i = review!.pending!.skill;
    const before = review!.skills[i]!.level;
    expect(before).toBeGreaterThanOrEqual(3);
    const failed = tutorTurn(review!, "I don't know");
    expect(failed.state.skills[i]!.level).toBe(before - 1);
    expect(failed.reply).toMatch(/down to level/);
    expect(tutorOverall(failed.state)).toBeLessThanOrEqual(tutorOverall(review!));
    const held = tutorTurn(review!, STRONG);
    expect(held.state.skills[i]!.level).toBeGreaterThanOrEqual(before);
  });

  it("handles show progress, harder, easier and just tell me without awarding levels", () => {
    const state = afterDiagnostic();
    const i = state.pending!.skill;
    const question = state.pending!.qa.q;

    const progress = tutorTurn(state, "Show progress");
    expect(levels(progress.state)).toEqual(levels(state));
    expect(progress.reply).toMatch(/\d+%/);
    expect(progress.reply).toContain(question); // and the question is put again
    expect(progress.state.pending).toEqual(state.pending);

    const harder = tutorTurn(state, "Harder");
    expect(harder.state.mode).toBe("harder");
    expect(harder.state.pending!.skill).toBe(i);
    expect(levels(harder.state)).toEqual(levels(state));

    const easier = tutorTurn(state, "Easier");
    expect(easier.state.mode).toBe("easier");
    expect(easier.reply).toMatch(/Think about|simplest/);

    const told = tutorTurn(state, "Just tell me");
    expect(told.reply).toContain(state.pending!.qa.ref!);
    expect(told.state.pending!.told).toBe(true);
    expect(levels(told.state)).toEqual(levels(state));
    // Repeating what was just given away earns nothing.
    const parroted = tutorTurn(told.state, STRONG);
    expect(parroted.state.skills[i]!.level).toBe(state.skills[i]!.level);
  });

  it("reaches the final assessment and completes after a plausible number of turns", () => {
    for (const target of [4, 5]) {
      let { state } = open(5, target);
      let turns = 0;
      let sawFinal = false;
      while (!tutorCompleted(state) && turns < 80) {
        ({ state } = tutorTurn(state, STRONG));
        sawFinal ||= state.phase === "final";
        turns++;
        expect(levels(state).every((l) => l >= 0 && l <= target)).toBe(true);
      }
      expect(tutorCompleted(state)).toBe(true);
      expect(sawFinal).toBe(true);
      expect(turns).toBeGreaterThanOrEqual(10);
      expect(turns).toBeLessThanOrEqual(40);
      expect(levels(state).every((l) => l === target)).toBe(true);
      expect(tutorOverall(state)).toBe(1);
      expect(tutorSkills(state).some((k) => k.focus)).toBe(false);
      // Afterwards it offers untracked practice.
      const after = tutorTurn(state, "another one");
      expect(tutorCompleted(after.state)).toBe(true);
      expect(levels(after.state)).toEqual(levels(state));
    }
  });

  it("never completes on 'I don't know' alone, and a failed final sends the learner back", () => {
    let { state } = open(4);
    for (let i = 0; i < 60; i++) ({ state } = tutorTurn(state, "I don't know"));
    expect(tutorCompleted(state)).toBe(false);
    expect(tutorOverall(state)).toBeLessThan(0.5);

    ({ state } = open(4));
    while (state.phase !== "final") ({ state } = tutorTurn(state, STRONG));
    const back = tutorTurn(state, "no idea");
    expect(back.state.phase).toBe("teaching");
    expect(tutorOverall(back.state)).toBeLessThan(1);
  });

  it("streams a reply as cumulative chunks that end with the whole text", () => {
    const reply = "One **two** three\n\nfour five [[Six seven]] eight.";
    const chunks = streamChunks(reply);
    expect(chunks.length).toBeGreaterThan(2);
    chunks.forEach((c, i) => {
      expect(reply.startsWith(c)).toBe(true);
      if (i > 0) expect(c.length).toBeGreaterThan(chunks[i - 1]!.length);
    });
    expect(chunks.at(-1)).toBe(reply);
    expect(streamChunks("")).toEqual([]);
  });
});

describe("mock backend: tutor sessions", () => {
  beforeEach(() => vi.useFakeTimers({ now: new Date(2026, 11, 27, 15, 0, 0) }));
  afterEach(() => vi.useRealTimers());

  const watch = (api: ReturnType<typeof createMockBackend>) => {
    const sessions: TutorSession[] = [];
    const deltas: { messageId: string; text: string }[] = [];
    const messages: TutorMessage[] = [];
    api.on("tutor:session", (s) => sessions.push(s));
    api.on("tutor:delta", (d) => deltas.push(d));
    api.on("tutor:message", (m) => messages.push(m.message));
    return { sessions, deltas, messages };
  };
  const settle = async <T,>(p: Promise<T>): Promise<T> => {
    await vi.runAllTimersAsync();
    return p;
  };

  it("seeds a completed session and one in progress, and derives note mastery from them", async () => {
    const api = createMockBackend({ speed: 0 });
    const list = sessionsOfKind(await api.tutorListSessions(), "tutor");
    expect(list).toHaveLength(2);
    expect(list.map((s) => s.completed)).toEqual([false, true]); // newest first
    const [current, done] = list as [TutorSession, TutorSession];
    expect(done.overall).toBe(1);
    expect(done.skills.every((k) => k.level === done.targetLevel && k.note)).toBe(true);
    expect(current.overall).toBeGreaterThan(0.2);
    expect(current.overall).toBeLessThan(1);
    expect(current.skills.filter((k) => k.focus)).toHaveLength(1);
    expect(new Set(current.skills.map((k) => k.level)).size).toBeGreaterThan(1);
    const { messages } = await api.tutorGetSession(current.id);
    expect(messages.length).toBeGreaterThan(8);
    expect(messages[0]?.role).toBe("tutor");
    expect(messages.at(-1)?.role).toBe("tutor");

    const graph = await api.getGraph();
    const mastery = (id: string) => graph.nodes.find((n) => n.id === id)?.mastery;
    expect(mastery("concepts/julius-caesar")).toBe(4);
    expect(mastery("concepts/entropy")).toBe(current.skills.find((k) => k.note === "concepts/entropy")?.level);
    expect(mastery("concepts/dna")).toBeNull();
    expect((await api.getNote("concepts/sulla")).mastery).toBe(4);
    expect((await api.getNote("concepts/dna")).mastery).toBeNull();
    expect(graph.nodes.filter((n) => n.mastery !== null).length).toBe(12);
  });

  it("starts at once as 'thinking', then streams the first message as cumulative deltas", async () => {
    const api = createMockBackend({ speed: 1 });
    const seen = watch(api);
    const started = api.tutorStart({ kind: "tutor", topic: null, noteIds: ["concepts/dna", "concepts/rna", "concepts/ribosome", "concepts/genetic-code"], targetLevel: null });
    await vi.advanceTimersByTimeAsync(100);
    const session = await started;
    expect(session.status).toBe("thinking");
    expect(session.title).toBe("DNA");
    expect(session.targetLevel).toBe(4);
    expect(session.skills.map((k) => k.name)).toEqual(["DNA", "RNA", "Ribosome", "Genetic code"]);
    expect(seen.deltas).toHaveLength(0); // still thinking
    const busy = expect(api.tutorSend(session.id, "hello", [])).rejects.toThrow(/still replying/);
    await vi.advanceTimersByTimeAsync(50);
    await busy;

    await vi.advanceTimersByTimeAsync(1500);
    expect(seen.deltas.length).toBeGreaterThan(3);
    expect(seen.messages).toHaveLength(0); // mid-stream
    await vi.runAllTimersAsync();

    expect(seen.messages).toHaveLength(1);
    const final = seen.messages[0]!;
    expect(final.role).toBe("tutor");
    expect(new Set(seen.deltas.map((d) => d.messageId))).toEqual(new Set([final.id]));
    seen.deltas.forEach((d, i) => {
      expect(final.text.startsWith(d.text)).toBe(true);
      if (i > 0) expect(d.text.length).toBeGreaterThan(seen.deltas[i - 1]!.text.length);
    });
    expect(seen.deltas.at(-1)?.text).toBe(final.text);
    expect(seen.sessions.map((s) => s.status)).toEqual(["thinking", "idle"]);
    expect((await settle(api.tutorListSessions()))[0]?.id).toBe(session.id);
  });

  it("answers move the skill map, and the levels reach the graph as mastery", async () => {
    const api = createMockBackend({ speed: 0 });
    const seen = watch(api);
    const s = await api.tutorStart({ kind: "tutor", topic: null, noteIds: ["concepts/dna", "concepts/rna", "concepts/ribosome", "concepts/genetic-code"], targetLevel: 4 });
    await vi.runAllTimersAsync();
    const answer = async (text: string) => {
      const m = await api.tutorSend(s.id, text, []);
      await vi.runAllTimersAsync();
      return m;
    };
    const user = await answer("I don't know");
    expect(user.role).toBe("user");
    expect(seen.messages.map((m) => m.role)).toEqual(["tutor", "user", "tutor"]);
    for (let i = 0; i < 40 && !seen.sessions.at(-1)?.completed; i++) {
      const { messages } = await api.tutorGetSession(s.id);
      const asked = messages.at(-1)!.text;
      // Answer with enough substance to count.
      await answer(`${asked} — because the molecule stores, copies and translates genetic information through base pairing, codons and the ribosome.`);
    }
    const last = seen.sessions.at(-1)!;
    expect(last.completed).toBe(true);
    expect(last.overall).toBe(1);
    expect(last.status).toBe("idle");
    const overall = seen.sessions.filter((x) => x.status === "idle").map((x) => x.overall);
    expect(overall[0]).toBe(0);
    expect(Math.max(...overall)).toBe(1);
    const g = await api.getGraph();
    expect(g.nodes.find((n) => n.id === "concepts/ribosome")?.mastery).toBe(4);
    const { messages } = await api.tutorGetSession(s.id);
    expect(messages.filter((m) => m.role === "user").length).toBeGreaterThanOrEqual(10);
  });

  it("can be cancelled mid-stream: no final message, the session goes idle, and the turn can be asked again", async () => {
    const api = createMockBackend({ speed: 1 });
    const seen = watch(api);
    const started = api.tutorStart({ kind: "tutor", topic: "Tides", noteIds: [], targetLevel: 5 });
    await vi.advanceTimersByTimeAsync(100);
    const s = await started;
    expect(s.targetLevel).toBe(5);
    expect(s.title).toBe("Tides");
    await vi.advanceTimersByTimeAsync(1400);
    const streamed = seen.deltas.length;
    expect(streamed).toBeGreaterThan(0);
    const cancelled = api.tutorCancel(s.id);
    await vi.runAllTimersAsync();
    await cancelled;
    expect(seen.deltas.length).toBe(streamed); // nothing more after the stop
    expect(seen.messages).toHaveLength(0);
    expect(seen.sessions.map((x) => x.status)).toEqual(["thinking", "idle"]);
    expect((await settle(api.tutorGetSession(s.id))).messages).toHaveLength(0);

    const again = api.tutorSend(s.id, "Begin the session.", []);
    await vi.runAllTimersAsync();
    await again;
    expect(seen.messages.map((m) => m.role)).toEqual(["user", "tutor"]);
    expect(seen.messages[1]?.text).toContain("Diagnostic 1 of");
  });

  it("the tutor-fail scenario fails the first and third turns; resending retries without repeating the message", async () => {
    const api = createMockBackend({ scenario: "tutor-fail", speed: 0 });
    const seen = watch(api);
    const s = await api.tutorStart({ kind: "tutor", topic: null, noteIds: ["concepts/entropy"], targetLevel: null });
    await vi.runAllTimersAsync();
    expect(seen.sessions.at(-1)?.status).toBe("failed");
    expect(seen.sessions.at(-1)?.error).toMatch(/exited before replying/);
    expect(seen.messages).toHaveLength(0);

    await api.tutorSend(s.id, "Begin the session.", []);
    await vi.runAllTimersAsync();
    expect(seen.sessions.at(-1)?.status).toBe("idle");
    expect(seen.sessions.at(-1)?.error).toBeNull();
    expect(seen.messages.map((m) => m.role)).toEqual(["user", "tutor"]);

    const first = await api.tutorSend(s.id, "It counts microstates.", []);
    await vi.runAllTimersAsync();
    expect(seen.sessions.at(-1)?.status).toBe("failed");
    const retried = await api.tutorSend(s.id, "It counts microstates.", []);
    await vi.runAllTimersAsync();
    expect(retried.id).toBe(first.id);
    expect(seen.sessions.at(-1)?.status).toBe("idle");
    const { messages } = await api.tutorGetSession(s.id);
    expect(messages.map((m) => m.role)).toEqual(["user", "tutor", "user", "tutor"]);
  });

  it("refuses to start without an agent or without anything to study, and deletes sessions", async () => {
    const none = createMockBackend({ scenario: "no-agent", speed: 0 });
    await expect(none.tutorStart({ kind: "tutor", topic: "Tides", noteIds: [], targetLevel: null })).rejects.toThrow(/No agent CLI/);
    expect(sessionsOfKind(await none.tutorListSessions(), "tutor")).toHaveLength(2); // earlier sessions stay readable

    const api = createMockBackend({ speed: 0 });
    await expect(api.tutorStart({ kind: "tutor", topic: "  ", noteIds: [], targetLevel: null })).rejects.toThrow(/topic or at least one note/);
    await expect(api.tutorGetSession("nope")).rejects.toThrow(/not found/);
    const [first] = await api.tutorListSessions();
    await api.tutorDeleteSession(first!.id);
    expect((await api.tutorListSessions()).map((s) => s.id)).not.toContain(first!.id);
    expect((await api.getGraph()).nodes.find((n) => n.id === "concepts/entropy")?.mastery).toBeNull();
    expect(await createMockBackend({ scenario: "empty", speed: 0 }).tutorListSessions()).toEqual([]);
  });
});

describe("mock backend: Screen Recording permission", () => {
  const memory = () => {
    const m = new Map<string, string>();
    return { getItem: (k: string) => m.get(k) ?? null, setItem: (k: string, v: string) => void m.set(k, v) };
  };

  it("is applied only after a restart, as on macOS", async () => {
    const storage = memory();
    let restarts = 0;
    const api = createMockBackend({ scenario: "no-permission", speed: 0, storage, restart: () => restarts++ });
    expect((await api.getStatus()).permissions.screenRecording).toBe(false);
    expect((await api.getStatus()).listening).toBe(false);
    await api.requestPermission("screenRecording");
    expect((await api.getStatus()).permissions.screenRecording).toBe(false); // not until the restart
    await api.restartApp();
    expect(restarts).toBe(1);
    const reopened = createMockBackend({ scenario: "no-permission", speed: 0, storage });
    expect((await reopened.getStatus()).permissions.screenRecording).toBe(true);
    expect((await reopened.getStatus()).listening).toBe(true);
    // Accessibility is picked up without a restart.
    await api.requestPermission("accessibility");
    expect((await api.getStatus()).permissions.accessibility).toBe(true);
  });

  it("a capture without the permission is saved without a screenshot and offers the fix", async () => {
    const api = createMockBackend({ scenario: "no-permission", speed: 0, storage: memory() });
    const notices: { kind: string; action?: string | null }[] = [];
    api.on("capture:notice", (n) => notices.push(n));
    const capture = await api.captureNow();
    expect(capture.screenshotPath).toBeNull();
    expect(notices).toEqual([expect.objectContaining({ kind: "noScreenRecording", action: "grantScreenRecording" })]);
    const ok = createMockBackend({ speed: 0, storage: memory() });
    expect((await ok.captureNow()).screenshotPath).not.toBeNull();
  });
});
