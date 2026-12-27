import { clampLevel, DEFAULT_TARGET, overallProgress } from "../tutor";
import type { TutorSkill } from "../types";

/**
 * A scripted Socratic tutor for the mock backend. It follows the method the real backend puts
 * in the agent's system prompt: split the topic into subskills, run a short diagnostic, then
 * teach by asking one question at a time, track each subskill on a 0–5 scale, be strict about
 * raising levels, re-test earlier subskills without warning, and finish with a final
 * assessment once every subskill reaches the target.
 *
 * It is a pure state machine — `tutorTurn(state, userText)` returns the reply and the next
 * state — so the backend only adds pacing (thinking delay, word-by-word streaming).
 */

export type QA = { q: string; ref: string | null };

export type SkillSeed = { name: string; note: string | null; bank: QA[] };

type SkillState = SkillSeed & { level: number; asked: number; lastAsked: number };

export type Pending = {
  skill: number;
  qa: QA;
  kind: "diagnostic" | "teach" | "review" | "final" | "practice";
  /** A smaller leading question has already been tried for this one. */
  nudged: boolean;
  /** The answer was given away with "just tell me": a good restatement earns no level. */
  told: boolean;
};

export type MockTutorState = {
  title: string;
  targetLevel: number;
  skills: SkillState[];
  phase: "start" | "diagnostic" | "teaching" | "final" | "done";
  diagnostic: number[];
  diagnosticAt: number;
  pending: Pending | null;
  /** Counts answered questions, for pacing the surprise re-tests and varying the phrasing. */
  turn: number;
  sinceReview: number;
  mode: "normal" | "harder" | "easier";
};

export type Verdict = "weak" | "partial" | "strong";

const STOP = new Set("about above after again against also among because been before being between both cannot could does doing down during each every from further have having here into itself just more most much must only other over same should some such than that their them then there these they this those through under until very were what when where which while will with within without would your yours".split(" "));

export function keywords(text: string): string[] {
  const out: string[] = [];
  for (const w of text.toLowerCase().normalize("NFKD").replace(/[\u0300-\u036f]/g, "").split(/[^a-z0-9]+/)) {
    if (w.length >= 4 && !STOP.has(w) && !out.includes(w)) out.push(w);
  }
  return out;
}

const DONT_KNOW = /\b(i\s+)?(do\s*n[o']?t|don’t|dunno|not)\s+(really\s+)?(know|sure|remember|recall)\b|\bno\s+idea\b|\bidk\b|\bnever\s+heard\b|\bforgot\b|^\s*(\?+|pass|skip|no|nope)\s*[.!]?\s*$/i;

/** How good an answer is: "I don't know"/a couple of words, a partial attempt, or a substantive answer. */
export function judge(answer: string, qa: QA): Verdict {
  const text = answer.trim();
  const words = text.split(/\s+/).filter(Boolean);
  if (words.length === 0 || DONT_KNOW.test(text)) return "weak";
  const mine = new Set(keywords(text));
  const overlap = qa.ref ? keywords(qa.ref).filter((k) => mine.has(k)).length : 0;
  if (words.length <= 2 && overlap === 0) return "weak";
  if (overlap >= 2 || words.length >= 14) return "strong";
  return "partial";
}

export type Command = "progress" | "harder" | "easier" | "tell";

export function parseCommand(text: string): Command | null {
  const t = text.trim().toLowerCase().replace(/[.!?]+$/, "");
  if (/^(show\s+(me\s+)?(my\s+)?progress|progress)$/.test(t)) return "progress";
  if (/^(make\s+it\s+)?harder(\s+please)?$/.test(t)) return "harder";
  if (/^(make\s+it\s+)?easier(\s+please)?$/.test(t)) return "easier";
  if (/^just\s+tell\s+me(\s+the\s+answer)?$/.test(t)) return "tell";
  return null;
}

const GENERIC = (topic: string): SkillSeed[] => [
  { name: "The core idea", note: null, bank: [{ q: `In your own words, what is ${topic}?`, ref: null }, { q: `Give a one-sentence definition of ${topic} that a newcomer could repeat back.`, ref: null }] },
  { name: "Key terms", note: null, bank: [{ q: `Name two or three terms someone must know to talk about ${topic}, and say what one of them means.`, ref: null }, { q: `Which term in ${topic} is most often misused, and what does it actually mean?`, ref: null }] },
  { name: "Why it matters", note: null, bank: [{ q: `What problem does ${topic} solve, or what question does it answer?`, ref: null }, { q: `What would be different if ${topic} did not exist or were false?`, ref: null }] },
  { name: "A worked example", note: null, bank: [{ q: `Walk me through one concrete example of ${topic}, step by step.`, ref: null }, { q: `Take your example and change one detail. What happens, and why?`, ref: null }] },
  { name: "Limits and edge cases", note: null, bank: [{ q: `Where does ${topic} stop applying? Give one case where it breaks down.`, ref: null }, { q: `What is a common misconception about ${topic}, and why is it wrong?`, ref: null }] },
];

/** Build a session's opening state from 4–10 subskills (padded with generic ones if needed). */
export function createTutorState(title: string, seeds: SkillSeed[], targetLevel: number | null): MockTutorState {
  const target = Math.max(1, clampLevel(targetLevel ?? DEFAULT_TARGET));
  const picked = seeds.slice(0, 10).map((s) => ({ ...s, bank: s.bank.length ? s.bank : [{ q: `In your own words, what is ${s.name}, and why does it matter?`, ref: null }] }));
  for (const g of GENERIC(title)) {
    if (picked.length >= 4) break;
    if (!picked.some((p) => p.name === g.name)) picked.push(g);
  }
  const skills: SkillState[] = picked.map((s) => ({ ...s, level: 0, asked: 0, lastAsked: -1 }));
  const n = skills.length;
  const count = n >= 8 ? 5 : n >= 6 ? 4 : 3;
  const diagnostic = Array.from({ length: count }, (_, i) => Math.floor((i * n) / count));
  return { title, targetLevel: target, skills, phase: "start", diagnostic, diagnosticAt: 0, pending: null, turn: 0, sinceReview: 0, mode: "normal" };
}

export function tutorSkills(state: MockTutorState): TutorSkill[] {
  const focus = state.phase === "done" || state.phase === "final" ? -1 : (state.pending?.skill ?? -1);
  return state.skills.map((s, i) => ({ name: s.name, level: s.level, note: s.note, focus: i === focus }));
}

export function tutorOverall(state: MockTutorState): number {
  return overallProgress(state.skills, state.targetLevel);
}

export function tutorCompleted(state: MockTutorState): boolean {
  return state.phase === "done";
}

const ref = (s: SkillSeed) => (s.note ? `[[${s.name}]]` : `**${s.name}**`);
const pick = <T,>(list: readonly T[], i: number): T => list[i % list.length] as T;

function nextQuestion(state: MockTutorState, i: number): QA {
  const s = state.skills[i] as SkillState;
  const qa = pick(s.bank, s.asked);
  s.asked++;
  s.lastAsked = state.turn;
  return qa;
}

function nudge(qa: QA): string {
  const keys = qa.ref ? keywords(qa.ref).slice(0, 3) : [];
  return keys.length >= 2 ? `Think about *${keys.join("*, *")}*.` : "Start with the simplest true thing you can say about it, even if it feels too obvious.";
}

function ask(state: MockTutorState, i: number, kind: Pending["kind"], lead: string): string {
  const s = state.skills[i] as SkillState;
  let qa = nextQuestion(state, i);
  let prefix = "";
  if (state.mode === "harder" && kind === "teach") {
    const other = state.skills.find((o, j) => j !== i && o.level >= 2) ?? state.skills.find((_, j) => j !== i);
    if (other && s.asked % 2 === 0) qa = { q: `How does ${ref(s)} connect to ${ref(other)}? Give the link in one or two sentences, then say what would break if it were not true.`, ref: null };
    else prefix = "No notes, and say *why*, not only *what*: ";
  }
  const hint = state.mode === "easier" && kind === "teach" ? `\n\n${nudge(qa)}` : "";
  state.pending = { skill: i, qa, kind, nudged: state.mode === "easier", told: false };
  return `${lead}\n\n${prefix}${qa.q}${hint}`;
}

function weakest(state: MockTutorState, avoid = -1): number {
  let best = -1;
  state.skills.forEach((s, i) => {
    if (s.level >= state.targetLevel || i === avoid) return;
    if (best === -1 || s.level < (state.skills[best] as SkillState).level) best = i;
  });
  if (best === -1 && avoid !== -1) return weakest(state);
  return best;
}

/** Choose and ask what comes next in the teaching phase: a surprise re-test, the weakest subskill, or the final. */
function advance(state: MockTutorState, feedback: string, avoid = -1): string {
  if (state.skills.every((s) => s.level >= state.targetLevel)) {
    state.phase = "final";
    const names = state.skills.slice(0, 3).map(ref);
    const qa: QA = { q: `Explain how ${names.slice(0, -1).join(", ")} and ${names[names.length - 1]} fit together, as if you were teaching someone who has never met any of them. Three or four sentences.`, ref: null };
    state.pending = { skill: -1, qa, kind: "final", nudged: false, told: false };
    return `${feedback}\n\nEvery subskill is at the target now, so here is the **final assessment**.\n\n${qa.q}`;
  }
  const last = state.pending?.skill ?? -1;
  if (state.sinceReview >= 3) {
    // Re-test something that already looked solid, without warning.
    let candidate = -1;
    state.skills.forEach((s, i) => {
      if (i === last || s.level < 3) return;
      if (candidate === -1 || s.lastAsked < (state.skills[candidate] as SkillState).lastAsked) candidate = i;
    });
    if (candidate !== -1) {
      state.sinceReview = 0;
      return ask(state, candidate, "review", `${feedback}\n\nBefore we go on, back to ${ref(state.skills[candidate] as SkillState)} for a moment.`);
    }
  }
  const i = weakest(state, avoid);
  const s = state.skills[i] as SkillState;
  const lead = i === last ? pick(["Staying with this one.", "One more on the same idea.", "Let's push on that."], state.turn) : `${pick(["Next:", "Now:", "Moving to"], state.turn)} ${ref(s)}.`;
  return ask(state, i, "teach", `${feedback}\n\n${lead}`);
}

function progressSummary(state: MockTutorState): string {
  const at = state.skills.filter((s) => s.level >= state.targetLevel).length;
  const low = [...state.skills].sort((a, b) => a.level - b.level)[0] as SkillState;
  const pct = Math.round(tutorOverall(state) * 100);
  return `You are **${pct}%** of the way to level ${state.targetLevel}: ${at} of ${state.skills.length} subskills are there. The one holding you back most is ${ref(low)} (level ${low.level}). The skill map beside this conversation has every level.`;
}

const YES = ["Yes.", "That's right.", "Exactly.", "Good — that holds up."];
const PARTIAL = ["You're partway there.", "Half of it.", "Close, but there is a piece missing."];

export function tutorTurn(prev: MockTutorState, userText: string | null): { reply: string; state: MockTutorState } {
  const state = structuredClone(prev);
  const text = (userText ?? "").trim();

  // ── Opening ──────────────────────────────────────────────────────────────────────────
  if (state.phase === "start" || !state.pending) {
    if (state.phase !== "start") return { reply: advance(state, "Let's pick it up again."), state };
    state.phase = "diagnostic";
    const n = state.diagnostic.length;
    const lead =
      `We're working on **${state.title}**. I've split it into ${state.skills.length} subskills — they are in the skill map, all at level 0 until you show me otherwise.\n\n` +
      `I won't lecture. I'll ask one question at a time and we'll build from your answers. First a short diagnostic of ${n} questions so I know where to start; "I don't know" is a useful answer.\n\n` +
      `**Diagnostic 1 of ${n}** — ${ref(state.skills[state.diagnostic[0] as number] as SkillState)}`;
    return { reply: ask(state, state.diagnostic[0] as number, "diagnostic", lead), state };
  }

  const pending = state.pending;
  const skill = pending.skill >= 0 ? (state.skills[pending.skill] as SkillState) : null;

  // ── Commands, available at any point ─────────────────────────────────────────────────
  const command = parseCommand(text);
  if (command === "progress") return { reply: `${progressSummary(state)}\n\nBack to the question:\n\n${pending.qa.q}`, state };
  if (command === "harder" || command === "easier") {
    state.mode = command;
    if (pending.kind !== "teach" || !skill) {
      return { reply: `${command === "harder" ? "I'll raise the difficulty" : "I'll take smaller steps"} once we are past this question.\n\n${pending.qa.q}`, state };
    }
    const lead = command === "harder" ? `Harder, then. Same subskill, ${ref(skill)}, with less to hold on to.` : `Smaller steps, then. Still ${ref(skill)}.`;
    return { reply: ask(state, pending.skill, "teach", lead), state };
  }
  if (command === "tell") {
    const answer = pending.qa.ref ?? `There is no single right answer here — a good one names the idea, says why it holds, and gives one example.`;
    state.pending = { ...pending, told: true, qa: { q: "Now, without looking at what I wrote: why is that true? Put it in your own words.", ref: pending.qa.ref } };
    return { reply: `Here it is, plainly:\n\n> ${answer}\n\nBeing told is not the same as knowing, so this one does not count toward your level yet.\n\n${state.pending.qa.q}`, state };
  }

  const verdict = judge(text, pending.qa);
  state.turn++;

  // ── Diagnostic ───────────────────────────────────────────────────────────────────────
  if (pending.kind === "diagnostic" && skill) {
    skill.level = verdict === "strong" ? 3 : verdict === "partial" ? 2 : /never\s+heard|no\s+idea/i.test(text) ? 0 : 1;
    state.diagnosticAt++;
    const n = state.diagnostic.length;
    if (state.diagnosticAt < n) {
      const i = state.diagnostic[state.diagnosticAt] as number;
      return { reply: ask(state, i, "diagnostic", `Noted.\n\n**Diagnostic ${state.diagnosticAt + 1} of ${n}** — ${ref(state.skills[i] as SkillState)}`), state };
    }
    // Subskills the diagnostic did not reach start at "heard of it": the notes exist, nothing is shown yet.
    const tested = new Set(state.diagnostic);
    state.skills.forEach((s, i) => {
      if (!tested.has(i)) s.level = 1;
    });
    state.phase = "teaching";
    state.sinceReview = 0;
    const strong = state.skills.filter((s) => s.level >= 3).map(ref);
    const list = strong.length > 1 ? `${strong.slice(0, -1).join(", ")} and ${strong[strong.length - 1]}` : strong[0];
    const summary = strong.length ? `You already have a working grip on ${list}; the rest needs building.` : "Nothing is solid yet, which is fine — we build from the ground.";
    return { reply: advance(state, `That's the diagnostic. ${summary} I've placed each subskill on the map; from here a level only goes up when you show it without help.`), state };
  }

  // ── Final assessment ─────────────────────────────────────────────────────────────────
  if (pending.kind === "final") {
    if (verdict === "weak") {
      const drop = state.skills[0] as SkillState;
      drop.level = Math.max(0, state.targetLevel - 1);
      state.phase = "teaching";
      state.pending = null;
      return { reply: advance(state, `Not yet. If the pieces don't connect when you explain them, one of them is not at level ${state.targetLevel}. I've taken ${ref(drop)} down a level and we'll rebuild it.`), state };
    }
    state.phase = "done";
    state.pending = { skill: -1, qa: { q: "", ref: null }, kind: "practice", nudged: false, told: false };
    return {
      reply:
        `That is a clear, connected explanation — you tied the ideas together rather than listing them.\n\n` +
        `**Session complete.** All ${state.skills.length} subskills are at level ${state.targetLevel} (${state.targetLevel >= 5 ? "you can teach this" : "you can do this independently"}). ` +
        `I've recorded the levels against your notes, so the graph shows what you have mastered. Send a message any time you want a practice question.`,
      state,
    };
  }

  // ── After completion: untracked practice ─────────────────────────────────────────────
  if (pending.kind === "practice") {
    const i = state.turn % state.skills.length;
    const s = state.skills[i] as SkillState;
    const qa = pick(s.bank, s.asked++);
    const lead = pending.qa.q ? (verdict === "strong" ? "Still solid." : "Worth revisiting — the levels stay as they are, this is only practice.") : "Happy to keep you sharp.";
    state.pending = { ...pending, qa };
    return { reply: `${lead}\n\nPractice, ${ref(s)}:\n\n${qa.q}`, state };
  }

  if (!skill) return { reply: advance(state, "Let's continue."), state };
  const cap = state.targetLevel;

  // ── Surprise re-test ─────────────────────────────────────────────────────────────────
  if (pending.kind === "review") {
    if (verdict === "strong") {
      const before = skill.level;
      skill.level = Math.min(cap, skill.level + 1);
      return { reply: advance(state, skill.level > before ? `${pick(YES, state.turn)} That came back without prompting, so ${ref(skill)} goes up to level ${skill.level}.` : `${pick(YES, state.turn)} ${ref(skill)} is holding.`), state };
    }
    skill.level = Math.max(1, skill.level - 1);
    return { reply: advance(state, `That one slipped: earlier you had it, now it did not come back cleanly. I've moved ${ref(skill)} down to level ${skill.level}; we will return to it.`, pending.skill), state };
  }

  // ── Teaching ─────────────────────────────────────────────────────────────────────────
  state.sinceReview++;
  if (verdict === "strong") {
    if (pending.told) return { reply: advance(state, "Good restatement. It stays at the same level until you produce it unprompted — I will ask again later."), state };
    skill.level = Math.min(cap, skill.level + 1);
    return { reply: advance(state, `${pick(YES, state.turn)} ${ref(skill)} moves up to level ${skill.level}.`), state };
  }
  if (verdict === "partial") {
    if (!pending.told && (skill.level < 2 || (pending.nudged && skill.level < 3))) {
      skill.level++;
      return { reply: advance(state, `${pick(PARTIAL, state.turn)} Enough to move ${ref(skill)} to level ${skill.level}, not further.`), state };
    }
    if (pending.nudged) return { reply: advance(state, `${pick(PARTIAL, state.turn)} I won't raise it on that; we will come back to it.`, pending.skill), state };
    state.pending = { ...pending, nudged: true };
    return { reply: `${pick(PARTIAL, state.turn)} What is missing from your answer? ${nudge(pending.qa)}\n\n${pending.qa.q}`, state };
  }
  // weak
  if (skill.level >= 3) skill.level--;
  if (pending.nudged) return { reply: advance(state, `Let's leave ${ref(skill)} for now and come at it from another side later.`, pending.skill), state };
  state.pending = { ...pending, nudged: true };
  const dropped = skill.level < (prev.skills[pending.skill] as SkillState).level ? ` (That takes ${ref(skill)} down to level ${skill.level}.)` : "";
  return { reply: `That's fine — let's make the step smaller.${dropped} ${nudge(pending.qa)}\n\nWith that in mind: ${pending.qa.q}`, state };
}

/** Split a reply into the cumulative chunks the backend streams through `tutor:delta`. */
export function streamChunks(reply: string, wordsPerChunk = 2): string[] {
  const parts = reply.match(/\S+\s*/g) ?? [];
  const out: string[] = [];
  let acc = "";
  parts.forEach((p, i) => {
    acc += p;
    if ((i + 1) % wordsPerChunk === 0 || i === parts.length - 1) out.push(acc);
  });
  return out;
}
