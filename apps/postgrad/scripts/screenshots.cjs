#!/usr/bin/env node
/* eslint-disable no-console */
/**
 * End-to-end pass over the UI in mock mode.
 *
 *   node scripts/screenshots.cjs            (or: bun run screenshots)
 *
 * Starts the Vite dev server on :1420 if nothing is listening there (and stops it afterwards),
 * visits every screen in dark and light themes, exercises the main flows, fails on any
 * console error / page error / failed assertion, and writes PNGs to ./screenshots.
 *
 * Playwright is expected to be installed globally (it is not a dependency of this package).
 */
const { spawn } = require("node:child_process");
const fs = require("node:fs");
const http = require("node:http");
const path = require("node:path");
const { chromium } = require("playwright");

const ROOT = path.resolve(__dirname, "..");
const OUT = path.join(ROOT, "screenshots");
const PORT = 1420;
const BASE = `http://localhost:${PORT}`;

function ping() {
  return new Promise((resolve) => {
    const req = http.get(BASE, (res) => {
      res.resume();
      resolve(res.statusCode === 200);
    });
    req.on("error", () => resolve(false));
    req.setTimeout(1000, () => {
      req.destroy();
      resolve(false);
    });
  });
}

async function ensureServer() {
  if (await ping()) {
    console.log(`using the server already running on ${BASE}`);
    return null;
  }
  const child = spawn(path.join(ROOT, "node_modules", ".bin", "vite"), ["--port", String(PORT), "--strictPort"], { cwd: ROOT, stdio: ["ignore", "pipe", "pipe"] });
  let out = "";
  child.stdout.on("data", (d) => (out += d));
  child.stderr.on("data", (d) => (out += d));
  for (let i = 0; i < 80; i++) {
    if (child.exitCode !== null) throw new Error(`vite exited early:\n${out}`);
    if (await ping()) {
      console.log(`started vite dev server (pid ${child.pid})`);
      return child;
    }
    await new Promise((r) => setTimeout(r, 250));
  }
  child.kill();
  throw new Error(`vite did not start:\n${out}`);
}

function assert(cond, msg) {
  if (!cond) throw new Error(`assertion failed: ${msg}`);
}

let server = null;
let browser = null;

/** Close the browser and stop the dev server, but only if this script started it. */
async function cleanup() {
  if (browser) await browser.close().catch(() => undefined);
  browser = null;
  if (server) {
    server.kill("SIGTERM");
    console.log(`stopped vite dev server (pid ${server.pid})`);
  }
  server = null;
}

async function run() {
  fs.mkdirSync(OUT, { recursive: true });
  for (const f of fs.readdirSync(OUT)) if (f.endsWith(".png")) fs.unlinkSync(path.join(OUT, f));

  server = await ensureServer();
  browser = await chromium.launch();
  const problems = [];
  const shots = [];

  async function newPage(theme, viewport = { width: 1440, height: 900 }) {
    const ctx = await browser.newContext({ viewport, deviceScaleFactor: 2, colorScheme: theme, reducedMotion: "no-preference" });
    const page = await ctx.newPage();
    page.on("console", (m) => {
      if (m.type() === "error") problems.push(`[${theme}] console.error: ${m.text()}`);
    });
    page.on("pageerror", (e) => problems.push(`[${theme}] pageerror: ${e.message}`));
    page.on("requestfailed", (r) => problems.push(`[${theme}] request failed: ${r.url()} ${r.failure()?.errorText}`));
    return page;
  }

  const shot = async (page, name) => {
    const file = path.join(OUT, `${name}.png`);
    await page.screenshot({ path: file });
    shots.push(path.relative(ROOT, file));
  };

  const open = async (page, hash, query = "") => {
    await page.goto(`${BASE}/${query}${hash}`);
    await page.waitForSelector("nav[aria-label=Main]");
  };

  const waitGraph = async (page, settle = 2600) => {
    await page.waitForSelector("[data-testid=graph-canvas] canvas");
    await page.waitForFunction(() => (window.__postgradGraph?.nodeIds().length ?? 0) > 0);
    await page.waitForTimeout(settle);
  };

  const nodePos = (page, id) => page.evaluate((i) => window.__postgradGraph.nodePos(i), id);
  const noteTitle = (page) => page.locator("[data-testid=note-title]").innerText();
  const waitTitle = (page, title) => page.waitForFunction((t) => document.querySelector("[data-testid=note-title]")?.textContent === t, title);

  for (const theme of ["dark", "light"]) {
    console.log(`\n== ${theme} ==`);
    const page = await newPage(theme);

    // ── Graph ────────────────────────────────────────────────────────────────────────
    await open(page, "#/graph");
    await waitGraph(page);
    assert((await page.evaluate(() => document.documentElement.dataset.theme)) === theme, "theme follows prefers-color-scheme");
    const summary = await page.locator("[data-testid=graph-summary]").innerText();
    assert(/^5\d notes · \d+ links$/.test(summary), `graph summary looks right (${summary})`);
    await shot(page, `01-graph-${theme}`);

    // hover: neighbours highlighted, the rest dimmed
    let p = await nodePos(page, "concepts/roman-republic");
    assert(p, "node position available");
    await page.mouse.move(p.x, p.y);
    await page.waitForTimeout(400);
    await shot(page, `02-graph-hover-${theme}`);

    // click a node → note panel
    p = await nodePos(page, "concepts/entropy");
    await page.mouse.click(p.x, p.y);
    await waitTitle(page, "Entropy");
    await page.waitForTimeout(900);
    assert((await page.locator(".prose-note table").count()) === 1, "markdown table rendered");
    assert((await page.locator(".prose-note .wikilink").count()) >= 10, "wikilinks rendered as links");
    assert((await page.locator(".prose-note .wikilink-missing").innerText()) === "Ergodic hypothesis", "unresolved wikilink is muted");
    assert((await page.locator(".prose-note").innerText()).includes("[[") === false, "no raw [[wikilinks]] left in the text");
    await page.mouse.move(700, 500);
    await shot(page, `03-note-panel-${theme}`);

    // follow a wikilink → panel changes and the graph re-centres on that node
    await page.locator('.prose-note [data-wikilink="concepts/shannon-entropy"]').first().click();
    await waitTitle(page, "Shannon entropy");
    await page.waitForTimeout(900);
    const box = await page.locator("[data-testid=graph-canvas]").boundingBox();
    p = await nodePos(page, "concepts/shannon-entropy");
    assert(Math.abs(p.x - (box.x + box.width / 2)) < 12 && Math.abs(p.y - (box.y + box.height / 2)) < 12, "graph re-centred on the linked note");
    assert(page.url().includes("note=concepts%2Fshannon-entropy"), "route reflects the open note");
    await shot(page, `04-note-followed-link-${theme}`);

    // backlink chip, then Back
    await page.locator('[data-testid=note-backlinks] [data-ref="concepts/data-compression"]').click();
    await waitTitle(page, "Data compression");
    await page.locator('button[aria-label="Back"]').click();
    await waitTitle(page, "Shannon entropy");
    // flashcards in the panel expand
    await page.locator("[data-testid=note-panel] li button[aria-expanded]").first().click();
    await page.locator("[data-testid=note-panel]").getByText("H(X) = −Σ p(x) log₂ p(x), measured in bits.").waitFor();
    await page.locator("[data-testid=note-panel] section").last().scrollIntoViewIfNeeded();
    await shot(page, `05-note-links-and-cards-${theme}`);
    await page.keyboard.press("Escape");
    await page.waitForSelector("[data-testid=note-panel]", { state: "detached" });

    // search → focuses a node
    await page.keyboard.press("/");
    await page.keyboard.type("hannibal");
    await page.waitForSelector('[data-hit="concepts/hannibal"]');
    await shot(page, `06-graph-search-${theme}`);
    await page.keyboard.press("Enter");
    await waitTitle(page, "Hannibal");
    await page.keyboard.press("Escape");

    // filters
    await page.locator('[data-filter="due"]').click();
    await page.waitForFunction(() => /\(of \d+\)/.test(document.querySelector("[data-testid=graph-summary]")?.textContent ?? ""));
    await page.locator('[data-filter="due"]').click();
    await page.locator("[data-testid=tag-filter]").selectOption("rome");
    await page.locator("[data-testid=graph-fit]").click();
    await page.waitForTimeout(1200);
    const romeSummary = await page.locator("[data-testid=graph-summary]").innerText();
    assert(/^2\d notes/.test(romeSummary), `tag filter narrows the graph (${romeSummary})`);
    await shot(page, `07-graph-filter-tag-${theme}`);
    await page.locator('button[aria-label="Clear filters"]').click();

    // shake indicator + capture toast
    await page.evaluate(() => window.__postgradMock.emit("shake:progress", { progress: 0.62 }));
    await page.waitForSelector('[data-testid=shake-indicator][data-visible="true"]');
    await page.waitForTimeout(250);
    await shot(page, `08-shake-progress-${theme}`);
    await page.evaluate(() => window.__postgradMock.emit("shake:progress", { progress: 0 }));

    // ── Review ───────────────────────────────────────────────────────────────────────
    const badge = Number(await page.locator("[data-testid=due-badge]").innerText());
    assert(badge > 0, "sidebar badge shows due count");
    await page.locator("[data-nav=review]").click();
    await page.waitForSelector("[data-testid=review-card]");
    const dueBefore = Number(await page.locator("[data-testid=stat-due]").innerText());
    const progBefore = await page.locator("[data-testid=session-progress]").innerText();
    await shot(page, `09-review-question-${theme}`);
    assert((await page.locator("[data-testid=card-answer]").count()) === 0, "answer hidden before reveal");
    await page.keyboard.press("Space");
    await page.waitForSelector("[data-testid=card-answer]");
    await page.waitForTimeout(300);
    await shot(page, `10-review-answer-${theme}`);
    const firstCard = await page.locator("[data-testid=review-card]").getAttribute("data-card-id");
    await page.keyboard.press("3");
    await page.waitForFunction((id) => document.querySelector("[data-testid=review-card]")?.getAttribute("data-card-id") !== id, firstCard);
    await page.waitForFunction(() => document.querySelector("[data-testid=stat-reviewed]")?.textContent === "1");
    assert(Number(await page.locator("[data-testid=stat-due]").innerText()) === dueBefore - 1, "grading reduces the due count");
    assert(Number(await page.locator("[data-testid=due-badge]").innerText()) === badge - 1, "badge follows the stats");
    assert((await page.locator("[data-testid=session-progress]").innerText()) !== progBefore, "session progress advances");
    // grade with a button, then open the source note from the card
    await page.locator("[data-testid=reveal]").click();
    await page.locator('[data-rating="1"]').click();
    await page.waitForFunction(() => document.querySelector("[data-testid=stat-reviewed]")?.textContent === "2");
    await page.locator("[data-testid=card-note-link]").click();
    await page.waitForSelector("[data-testid=note-title]");
    await page.waitForTimeout(300);
    await shot(page, `11-review-with-note-${theme}`);
    await page.keyboard.press("Escape");

    // ── Inbox ────────────────────────────────────────────────────────────────────────
    await page.locator("[data-nav=inbox]").click();
    await page.waitForSelector("[data-testid=inbox-screen]");
    assert((await page.locator('[data-capture][data-status="pending"]').count()) === 2, "two pending captures");
    assert((await page.locator("[data-testid=capture-error]").count()) === 1, "failed capture shows its error");
    await page.waitForTimeout(300);
    await shot(page, `12-inbox-${theme}`);
    await page.locator("[data-testid=process-now]").click();
    await page.waitForSelector('[data-testid=run-detail][data-status="running"]');
    await page.waitForSelector('[data-capture][data-status="processing"]');
    await page.waitForFunction(() => (document.querySelector("[data-testid=run-log]")?.textContent ?? "").includes("Searching vault"));
    await shot(page, `13-inbox-running-${theme}`);
    await page.waitForSelector('[data-testid=run-detail][data-status="succeeded"]', { timeout: 30000 });
    await page.locator("[data-testid=run-summary]").waitFor();
    assert((await page.locator('[data-capture][data-status="pending"]').count()) === 0, "pending captures were processed");
    assert((await page.locator('[data-testid=toast][data-tone="ok"]').count()) >= 1, "toast when the run finishes");
    assert((await page.locator("[data-testid=run-log]").innerText()).includes("Done"), "log streamed to the end");
    await shot(page, `14-inbox-finished-${theme}`);
    // retry the failed capture, capture now, delete it again
    await page.locator('[data-action="retry"]').click();
    await page.waitForFunction(() => document.querySelectorAll('[data-capture][data-status="failed"]').length === 0);
    await page.locator("[data-testid=capture-now]").click();
    await page.waitForFunction(() => document.querySelectorAll("[data-capture]").length === 8);
    await page.locator("[data-capture]").first().hover();
    await page.locator("[data-capture]").first().locator('[data-action="delete"]').click();
    await page.waitForFunction(() => document.querySelectorAll("[data-capture]").length === 7);
    // an older run's stored log loads on demand
    await page.locator('[data-run][data-status="failed"]').click();
    await page.waitForFunction(() => (document.querySelector("[data-testid=run-log]")?.textContent ?? "").includes("rate_limit_error"));
    await shot(page, `15-inbox-failed-run-${theme}`);

    // the new notes are in the graph
    await page.locator("[data-nav=graph]").click();
    await waitGraph(page, 1500);
    const grown = await page.locator("[data-testid=graph-summary]").innerText();
    assert(Number(grown.split(" ")[0]) === Number(summary.split(" ")[0]) + 4, `graph grew after processing (${summary} → ${grown})`);
    p = await nodePos(page, "concepts/kolmogorov-complexity");
    assert(p, "new note is a node in the graph");
    await page.mouse.click(p.x, p.y);
    await waitTitle(page, "Kolmogorov complexity");
    await page.waitForTimeout(900);
    await shot(page, `16-graph-new-note-${theme}`);
    await page.keyboard.press("Escape");

    // ── Settings ─────────────────────────────────────────────────────────────────────
    await page.locator("[data-nav=settings]").click();
    await page.waitForSelector("[data-testid=settings-screen]");
    await shot(page, `17-settings-${theme}`);
    await page.getByRole("radio", { name: "Codex" }).click();
    await page.waitForFunction(() => document.querySelector('[data-agent="Codex"]')?.textContent?.includes("In use"));
    const web = page.getByRole("switch", { name: "Agent web access" });
    await web.click();
    assert((await web.getAttribute("aria-checked")) === "false", "toggle flips");
    const perDay = page.getByRole("spinbutton", { name: "New cards per day" });
    await perDay.fill("3");
    await perDay.press("Enter");
    await page.getByRole("switch", { name: "Shake to capture" }).click();
    await page.waitForFunction(() => document.querySelector("[data-testid=settings-screen]")?.textContent?.includes("Off. Use Capture now instead."));
    const saved = await page.evaluate(() => window.__postgradMock.getSettings());
    assert(saved.agent === "codex" && saved.agentWebAccess === false && saved.newCardsPerDay === 3 && saved.shakeEnabled === false, `settings reached the backend (${JSON.stringify(saved)})`);
    await page.locator("[data-testid=settings-screen] .overflow-y-auto").evaluate((el) => el.scrollTo(0, el.scrollHeight));
    await page.waitForTimeout(200);
    await shot(page, `18-settings-changed-${theme}`);
    // reorganize jumps to the inbox and runs
    await page.locator("[data-testid=settings-screen] .overflow-y-auto").evaluate((el) => el.scrollTo(0, 0));
    await page.locator("[data-testid=reorganize]").click();
    await page.waitForSelector('[data-testid=run-detail][data-status="running"]');
    await page.locator("[data-testid=cancel-run]").click();
    await page.waitForSelector('[data-testid=run-detail][data-status="cancelled"]', { timeout: 15000 });

    // manual theme toggle overrides the system preference
    await page.locator("[data-testid=theme-toggle]").click(); // system → dark
    await page.locator("[data-testid=theme-toggle]").click(); // dark → light
    assert((await page.evaluate(() => document.documentElement.dataset.theme)) === "light", "manual toggle sets light");
    await page.locator("[data-testid=theme-toggle]").click(); // light → system
    assert((await page.evaluate(() => document.documentElement.dataset.theme)) === theme, "toggle returns to system");
    await page.context().close();

    // ── Review: finish the whole session ─────────────────────────────────────────────
    const rv = await newPage(theme);
    await open(rv, "#/review");
    await rv.waitForSelector("[data-testid=review-card]");
    for (let i = 0; i < 120; i++) {
      if (await rv.locator("[data-testid=review-done]").count()) break;
      await rv.keyboard.press("Space");
      await rv.waitForSelector("[data-testid=card-answer]");
      const id = await rv.locator("[data-testid=review-card]").getAttribute("data-card-id");
      await rv.keyboard.press("4");
      await rv.waitForFunction((prev) => !!document.querySelector("[data-testid=review-done]") || document.querySelector("[data-testid=review-card]")?.getAttribute("data-card-id") !== prev, id);
    }
    await rv.locator("[data-testid=review-done]").waitFor();
    assert((await rv.locator("[data-testid=stat-due]").innerText()) === "0", "nothing due after the session");
    await rv.waitForSelector("[data-testid=due-badge]", { state: "detached", timeout: 5000 }); // badge disappears when caught up
    await rv.waitForTimeout(200);
    await shot(rv, `19-review-caught-up-${theme}`);
    await rv.context().close();

    // ── Scenarios ────────────────────────────────────────────────────────────────────
    const sc = await newPage(theme);
    await open(sc, "#/graph", "?mock=empty");
    await sc.waitForSelector("[data-testid=graph-empty]");
    await shot(sc, `20-empty-graph-${theme}`);
    await sc.locator("[data-nav=review]").click();
    await sc.getByText("No flashcards yet").waitFor();
    await shot(sc, `21-empty-review-${theme}`);
    await sc.locator("[data-nav=inbox]").click();
    await sc.getByText("No captures yet").waitFor();
    await shot(sc, `22-empty-inbox-${theme}`);
    // first capture from the empty state → agent writes the first note
    await sc.locator("[data-nav=graph]").click();
    await sc.locator("[data-testid=empty-capture]").click();
    await sc.locator('[data-testid=toast][data-tone="ok"]').waitFor();
    await sc.locator("[data-nav=inbox]").click();
    await sc.locator("[data-testid=process-now]").click();
    await sc.waitForSelector('[data-testid=run-detail][data-status="succeeded"]', { timeout: 30000 });
    await sc.locator("[data-nav=graph]").click();
    await waitGraph(sc, 1200);
    assert((await sc.locator("[data-testid=graph-summary]").innerText()).startsWith("2 notes"), "first capture produced the first notes");

    await open(sc, "#/inbox", "?mock=no-agent");
    await sc.waitForSelector("[data-testid=no-agent]");
    assert(await sc.locator("[data-testid=process-now]").isDisabled(), "cannot process without an agent");
    await shot(sc, `23-no-agent-inbox-${theme}`);
    await sc.locator("[data-nav=settings]").click();
    await sc.waitForSelector('[data-agent="Codex"][data-found="false"]');
    await shot(sc, `24-no-agent-settings-${theme}`);

    // ── Tutor ────────────────────────────────────────────────────────────────────────
    const STRONG = "I think it is because the institutions built for a small city could not cope with an empire, its wealth and the armies that came with it.";
    const tutorCount = (pg) => pg.locator("[data-testid=tutor-conversation] [data-role=tutor][data-message]").count();
    const lastTutor = (pg) => pg.locator("[data-testid=tutor-conversation] [data-role=tutor][data-message]").last().innerText();
    const waitReply = async (pg, before) => {
      await pg.waitForFunction((n) => document.querySelectorAll("[data-testid=tutor-conversation] [data-role=tutor][data-message]").length > n, before, { timeout: 30000 });
      await pg.waitForSelector('[data-testid=tutor-conversation][data-status="idle"]');
    };
    const say = async (pg, text) => {
      const before = await tutorCount(pg);
      await pg.locator("[data-testid=tutor-input]").fill(text);
      await pg.keyboard.press("Enter");
      await waitReply(pg, before);
    };
    const skillLevels = (pg) => pg.locator("[data-skill]").evaluateAll((els) => els.map((e) => Number(e.dataset.level)));

    const tp = await newPage(theme);
    await open(tp, "#/tutor");
    // seeded: one session in progress (shown first), one completed
    await tp.waitForSelector("[data-testid=tutor-conversation] [data-role=tutor][data-message]");
    assert((await tp.locator("[data-session]").count()) === 2, "two seeded tutor sessions");
    assert((await tp.locator('[data-session][data-completed="true"] [data-testid=session-mastered]').count()) === 1, "completed session is marked mastered in the list");
    assert((await tp.locator("[data-testid=tutor-title]").innerText()) === "Entropy and information", "the newest session opens by default");
    assert((await tp.locator("[data-skill]").count()) === 7, "skill map lists the subskills");
    assert((await tp.locator("[data-testid=target-marker]").count()) === 7, "every subskill shows the target marker");
    assert((await tp.locator('[data-skill][data-focus="true"]').count()) === 1, "exactly one subskill is the current focus");
    assert(/^\d+%$/.test(await tp.locator("[data-testid=skill-map-overall]").innerText()), "overall percentage shown");
    assert((await tp.locator("[data-testid=tutor-conversation] .wikilink").count()) > 3, "tutor messages render wikilinks");
    assert((await tp.locator("[data-testid=tutor-scroll]").evaluate((el) => el.scrollHeight - el.scrollTop - el.clientHeight)) < 4, "conversation opens at the latest message");
    await tp.waitForTimeout(300);
    await shot(tp, `30-tutor-session-${theme}`);

    // start a session from the Tutor screen: topic + searched note + a quick pick
    await tp.locator("[data-testid=new-session]").click();
    await tp.waitForSelector("[data-testid=tutor-new]");
    assert(await tp.locator("[data-testid=tutor-start]").isDisabled(), "cannot start with nothing to study");
    await tp.locator("[data-testid=tutor-topic]").fill("Why the Roman Republic fell");
    await tp.locator('[data-pick="hub:concepts/roman-republic"]').click();
    const pickedHub = await tp.locator("[data-picked]").count();
    assert(pickedHub >= 5, `a concept quick pick adds it with its neighbours (${pickedHub})`);
    await tp.locator("[data-testid=tutor-note-search]").fill("hannibal");
    await tp.waitForSelector('[data-add="concepts/hannibal"]');
    await shot(tp, `31-tutor-new-session-${theme}`);
    await tp.locator('[data-add="concepts/hannibal"]').click();
    assert((await tp.locator("[data-picked]").count()) === pickedHub + 1, "a searched note is added");
    await tp.locator('[data-pick="tag:rome"]').click();
    assert((await tp.locator("[data-picked]").count()) > pickedHub + 1, "a tag quick pick adds its notes");
    await tp.locator("[data-testid=tutor-start]").click();
    await tp.waitForSelector("[data-testid=tutor-thinking]");
    assert(tp.url().includes("#/tutor?session="), "route points at the new session");
    assert(await tp.locator("[data-testid=tutor-input]").isDisabled(), "composer is disabled while the tutor is thinking");
    assert((await tp.locator("[data-testid=tutor-badge]").count()) === 1, "rail shows the tutor is working");
    await shot(tp, `32-tutor-thinking-${theme}`);
    // live stream: the in-progress message grows
    await tp.waitForFunction(() => (document.querySelector("[data-testid=tutor-draft]")?.textContent ?? "").length > 150);
    const midLen = await tp.locator("[data-testid=tutor-draft]").evaluate((el) => el.textContent.length);
    assert((await tp.locator("[data-testid=tutor-stop]").count()) === 1, "Stop is offered while streaming");
    await shot(tp, `33-tutor-streaming-${theme}`);
    await waitReply(tp, 0);
    assert((await tp.locator("[data-testid=tutor-draft]").count()) === 0, "the draft is replaced by the final message");
    assert((await tutorCount(tp)) === 1, "one tutor message, not two");
    const opening = await lastTutor(tp);
    assert(opening.length > midLen && opening.includes("Diagnostic 1 of 5"), "first message opens the diagnostic");
    assert((await tp.locator("[data-testid=tutor-title]").innerText()) === "Why the Roman Republic fell", "session is titled by its topic");
    assert((await skillLevels(tp)).every((l) => l === 0), "all subskills start at level 0");

    // Shift+Enter makes a new line, Enter sends
    const input = tp.locator("[data-testid=tutor-input]");
    await input.fill("Two consuls, elected each year,");
    await tp.keyboard.press("Shift+Enter");
    await tp.keyboard.type("each able to veto the other; the Senate steered policy and the assemblies passed laws and elected magistrates.");
    assert((await input.inputValue()).includes("\n"), "Shift+Enter inserts a new line");
    assert((await tp.locator('[data-role="user"]').count()) === 0, "Shift+Enter does not send");
    await tp.keyboard.press("Enter");
    await waitReply(tp, 1);
    assert((await input.inputValue()) === "", "composer is cleared after sending");
    assert((await tp.locator('[data-role="user"]').count()) === 1, "the user's message is shown once");
    // the rest of the diagnostic: a short "don't know", then real answers
    await say(tp, "I don't know");
    await say(tp, STRONG);
    await say(tp, "Something about the army, I think.");
    await say(tp, STRONG);
    assert((await lastTutor(tp)).includes("That's the diagnostic"), "diagnostic ends after five questions");
    const placed = await skillLevels(tp);
    assert(new Set(placed).size >= 3 && placed.every((l) => l >= 1), `diagnostic places the subskills at different levels (${placed})`);
    assert((await tp.locator('[data-skill][data-change="up"]').count()) >= 5, "level changes are highlighted");
    await shot(tp, `34-tutor-diagnostic-done-${theme}`);

    // teaching: a substantive answer raises the focused subskill by one
    const focusBefore = await tp.locator('[data-skill][data-focus="true"]').getAttribute("data-skill");
    const levelBefore = Number(await tp.locator('[data-skill][data-focus="true"]').getAttribute("data-level"));
    const overallBefore = await tp.locator("[data-testid=skill-map-overall]").innerText();
    await say(tp, STRONG);
    const levelAfter = Number(await tp.locator(`[data-skill="${focusBefore}"]`).getAttribute("data-level"));
    assert(levelAfter === levelBefore + 1, `a good answer raises the level by one (${levelBefore} → ${levelAfter})`);
    assert((await tp.locator(`[data-skill="${focusBefore}"] [data-testid=level-change]`).innerText()).replace(/\s+/g, " ").includes(`${levelBefore} → ${levelAfter}`), "the change is spelled out on the row");
    assert((await tp.locator("[data-testid=skill-map-overall]").innerText()) !== overallBefore, "overall percentage moves");
    await shot(tp, `35-tutor-level-up-${theme}`);

    // a surprise re-test answered badly lowers a level
    for (let i = 0; i < 8 && !(await lastTutor(tp)).includes("Before we go on"); i++) await say(tp, STRONG);
    assert((await lastTutor(tp)).includes("Before we go on"), "the tutor re-tests an earlier subskill");
    const reviewed = await tp.locator('[data-skill][data-focus="true"]').getAttribute("data-skill");
    const reviewedLevel = Number(await tp.locator(`[data-skill="${reviewed}"]`).getAttribute("data-level"));
    await say(tp, "I don't remember");
    await tp.waitForSelector(`[data-skill="${reviewed}"][data-change="down"]`);
    assert(Number(await tp.locator(`[data-skill="${reviewed}"]`).getAttribute("data-level")) === reviewedLevel - 1, "a failed review lowers the level");
    await shot(tp, `36-tutor-level-down-${theme}`);

    // quick action chip
    const usersBefore = await tp.locator('[data-role="user"]').count();
    let n = await tutorCount(tp);
    await tp.locator('[data-quick="Show progress"]').click();
    await waitReply(tp, n);
    assert((await tp.locator('[data-role="user"]').last().innerText()) === "Show progress" && (await tp.locator('[data-role="user"]').count()) === usersBefore + 1, "the chip sends its phrase");
    assert(/You are \d+% of the way/.test(await lastTutor(tp)), "the tutor reports progress");
    await shot(tp, `37-tutor-show-progress-${theme}`);

    // scrolling up while a reply streams is respected; "Latest" jumps back
    n = await tutorCount(tp);
    await tp.locator('[data-quick="Harder"]').click();
    await tp.waitForSelector("[data-testid=tutor-draft]");
    await tp.locator("[data-testid=tutor-scroll]").evaluate((el) => (el.scrollTop = 0));
    await waitReply(tp, n);
    assert((await tp.locator("[data-testid=tutor-scroll]").evaluate((el) => el.scrollTop)) < 5, "auto-scroll does not fight a reader who scrolled up");
    await tp.locator("[data-testid=tutor-jump]").click();
    assert((await tp.locator("[data-testid=tutor-scroll]").evaluate((el) => el.scrollHeight - el.scrollTop - el.clientHeight)) < 4, "Latest jumps to the newest message");

    // stop a reply mid-stream, then ask again
    n = await tutorCount(tp);
    await tp.locator('[data-quick="Easier"]').click();
    await tp.waitForFunction(() => (document.querySelector("[data-testid=tutor-draft]")?.textContent ?? "").length > 20);
    await tp.locator("[data-testid=tutor-stop]").click();
    await tp.waitForSelector("[data-testid=tutor-stopped]");
    assert((await tp.locator("[data-testid=tutor-draft]").count()) === 0 && (await tutorCount(tp)) === n, "a stopped reply leaves no partial message");
    assert(!(await tp.locator("[data-testid=tutor-input]").isDisabled()), "composer is usable again after Stop");
    await tp.waitForTimeout(200);
    await shot(tp, `38-tutor-stopped-${theme}`);
    await tp.locator("[data-testid=tutor-resume]").click();
    await waitReply(tp, n);
    assert((await tp.locator("[data-testid=tutor-stopped]").count()) === 0, "asking again gets the reply");
    assert((await tp.locator('[data-role="user"]').filter({ hasText: /^Easier$/ }).count()) === 1, "the resent message is not shown twice");

    // a wikilink in a tutor message opens the note beside the conversation; the skill map folds away
    await tp.locator("[data-testid=tutor-conversation] [data-role=tutor] .wikilink").last().click();
    await tp.waitForSelector("[data-testid=note-title]");
    assert(tp.url().includes("#/tutor?session=") && tp.url().includes("note="), "the note opens on the Tutor screen");
    await tp.locator("[data-testid=skill-map-toggle]").click();
    await tp.waitForSelector("[data-testid=skill-map-drawer]");
    await tp.waitForTimeout(300);
    await shot(tp, `39-tutor-note-and-skill-drawer-${theme}`);
    await tp.locator('button[aria-label="Close skill map"]').click();
    await tp.locator('button[aria-label="Close note (Esc)"]').click();
    await tp.waitForSelector("[data-testid=note-panel]", { state: "detached" });
    // a subskill links to its note
    await tp.locator("[data-skill] button").first().click();
    await tp.waitForSelector("[data-testid=note-title]");
    await tp.locator('button[aria-label="Close note (Esc)"]').click();

    // the completed session
    await tp.locator('[data-session][data-completed="true"]').click();
    await tp.waitForSelector('[data-testid=tutor-conversation][data-completed="true"]');
    await tp.waitForSelector("[data-testid=tutor-completed]");
    assert((await tp.locator("[data-testid=skill-map-mastered]").count()) === 1, "skill map shows the mastered state");
    assert((await skillLevels(tp)).every((l) => l === 4), "every subskill of the completed session is at the target");
    await tp.waitForTimeout(300);
    await shot(tp, `40-tutor-completed-${theme}`);

    // "Teach me this" from a note on the graph
    await open(tp, "#/graph?note=concepts%2Fshannon-entropy");
    await waitGraph(tp, 2200);
    await waitTitle(tp, "Shannon entropy");
    assert((await tp.locator("[data-testid=note-panel] [data-testid=mastery-chip]").getAttribute("data-level")) !== null, "note header shows the mastery chip");
    await shot(tp, `41-note-teach-me-${theme}`);
    await tp.locator("[data-testid=teach-me]").click();
    await tp.waitForSelector("[data-testid=tutor-conversation]");
    assert(tp.url().includes("#/tutor?session=") && !tp.url().includes("note="), "Teach me this navigates to the new session");
    await waitReply(tp, 0);
    assert((await tp.locator("[data-testid=tutor-title]").innerText()) === "Shannon entropy", "the session is about the note");
    const taught = await tp.locator("[data-skill]").evaluateAll((els) => els.map((e) => e.dataset.skill));
    assert(taught[0] === "Shannon entropy" && taught.length >= 4 && taught.includes("Information theory"), `it covers the note and its linked concepts (${taught})`);
    assert((await tp.locator("[data-session]").count()) === 4, "the new session is in the list");
    await shot(tp, `42-tutor-from-note-${theme}`);
    // delete it again (two clicks)
    await tp.locator("[data-testid=tutor-delete]").click();
    await tp.locator("[data-testid=tutor-delete-confirm]").click();
    await tp.waitForFunction(() => document.querySelectorAll("[data-session]").length === 3);

    // mastery on the graph
    await tp.locator("[data-nav=graph]").click();
    await waitGraph(tp, 1500);
    await tp.locator("[data-testid=tag-filter]").selectOption("rome");
    await tp.locator("[data-testid=graph-fit]").click();
    await tp.waitForTimeout(1300);
    assert((await tp.locator("[data-testid=mastery-legend]").count()) === 1, "graph legend explains the mastery arc");
    const masteries = await tp.evaluate(async () => (await window.__postgradMock.getGraph()).nodes.filter((x) => x.mastery !== null).length);
    assert(masteries >= 15, `tutor levels reach the graph as mastery (${masteries} notes)`);
    await tp.mouse.move(700, 880);
    await shot(tp, `43-graph-mastery-${theme}`);
    p = await nodePos(tp, "concepts/julius-caesar");
    await tp.mouse.move(p.x, p.y);
    await tp.getByText("mastery 4/5").waitFor();
    await tp.context().close();

    // a failed turn, and Retry
    const tf = await newPage(theme);
    await open(tf, "#/tutor?session=new", "?mock=tutor-fail");
    await tf.locator("[data-testid=tutor-topic]").fill("How tides work");
    await tf.keyboard.press("Enter");
    await tf.waitForSelector("[data-testid=tutor-error]");
    assert((await tf.locator("[data-testid=tutor-error]").innerText()).includes("exited before replying"), "the agent's error is shown inline");
    assert((await tf.locator("[data-testid=tutor-retry]").innerText()).includes("begin the session"), "a failed first turn offers to begin again");
    assert((await tf.locator('[data-session][data-status="failed"]').count()) === 1, "the list marks the failed session");
    await tf.waitForTimeout(200);
    await shot(tf, `44-tutor-failed-${theme}`);
    await tf.locator("[data-testid=tutor-retry]").click();
    await waitReply(tf, 0);
    assert((await tf.locator("[data-testid=tutor-error]").count()) === 0, "the error clears once the retry works");
    assert((await tf.locator("[data-skill]").count()) === 4, "a free-text topic gets generic subskills");
    // a later turn fails too: Retry resends the same answer, shown once
    await tf.locator("[data-testid=tutor-input]").fill("The Moon's gravity pulls the ocean into two bulges.");
    await tf.keyboard.press("Enter");
    await tf.waitForSelector("[data-testid=tutor-error]");
    await shot(tf, `45-tutor-failed-midway-${theme}`);
    await tf.locator("[data-testid=tutor-retry]").click();
    await waitReply(tf, 1);
    assert((await tf.locator('[data-role="user"]').filter({ hasText: "two bulges" }).count()) === 1, "the retried answer appears once");
    assert((await lastTutor(tf)).includes("Diagnostic 2 of 3"), "the conversation carries on after the retry");

    // no agent: explained, existing sessions readable, nothing can be sent
    await open(tf, "#/tutor", "?mock=no-agent");
    await tf.waitForSelector("[data-testid=tutor-no-agent]");
    await tf.waitForSelector("[data-testid=tutor-conversation] [data-role=tutor][data-message]");
    assert(await tf.locator("[data-testid=tutor-input]").isDisabled(), "cannot answer without an agent");
    await shot(tf, `46-tutor-no-agent-${theme}`);
    await tf.locator("[data-testid=new-session]").click();
    await tf.locator("[data-testid=tutor-topic]").fill("Anything");
    assert(await tf.locator("[data-testid=tutor-start]").isDisabled(), "cannot start a session without an agent");
    // empty vault: the start form, topic only
    await open(tf, "#/tutor", "?mock=empty");
    await tf.waitForSelector("[data-testid=tutor-new]");
    await tf.getByText("Your vault has no notes yet").waitFor();
    await shot(tf, `47-tutor-empty-${theme}`);
    await tf.context().close();

    // ── Screen Recording: banner → Grant access → Restart ────────────────────────────
    const pm = await newPage(theme);
    await open(pm, "#/graph", "?mock=no-permission");
    await waitGraph(pm, 1500);
    await pm.waitForSelector('[data-testid=sr-banner][data-step="grant"]');
    assert((await pm.locator("[data-testid=sr-banner-text]").innerText()).startsWith("Screen Recording permission is not granted yet"), "banner explains the missing permission");
    await shot(pm, `48-permission-banner-${theme}`);
    // a capture reports it too, in a toast that stays and carries the same button
    await pm.locator("[data-testid=rail-capture]").click();
    await pm.waitForSelector('[data-testid=toast][data-fix="grantScreenRecording"] [data-testid=sr-grant]');
    await pm.waitForTimeout(9000);
    assert((await pm.locator('[data-testid=toast][data-fix="grantScreenRecording"]').count()) === 1, "a toast with an action stays until dismissed");
    assert((await pm.locator('[data-testid=toast]').count()) === 1, "ordinary toasts still go away");
    await shot(pm, `49-permission-toast-${theme}`);
    await pm.locator('[data-testid=toast] [data-testid=sr-grant]').click();
    await pm.waitForSelector('[data-testid=sr-banner][data-step="restart"]');
    assert((await pm.locator("[data-testid=sr-banner-text]").innerText()) === "Turn on postgrad under Screen Recording in System Settings, then restart postgrad.", "after Grant access the banner asks for the restart");
    assert((await pm.locator('[data-testid=toast] [data-testid=sr-restart]').count()) === 1 && (await pm.locator("[data-testid=toast]").innerText()).includes("then restart postgrad"), "the toast changes in the same way");
    assert((await pm.locator("[data-testid=sr-banner] [data-testid=sr-restart]").innerText()) === "Restart postgrad", "Restart postgrad button offered");
    await shot(pm, `50-permission-restart-${theme}`);
    await pm.locator('[data-testid=toast] button[aria-label="Dismiss"]').click();
    await pm.waitForSelector("[data-testid=toast]", { state: "detached" });
    await pm.locator("[data-nav=inbox]").click();
    await pm.waitForSelector('[data-testid=inbox-screen] [data-testid=sr-banner][data-step="restart"]');
    await shot(pm, `51-permission-inbox-${theme}`);
    await pm.locator("[data-nav=settings]").click();
    await pm.waitForSelector('[data-testid=perm-screenRecording][data-granted="false"] [data-testid=sr-restart]');
    await pm.locator("[data-testid=perm-screenRecording]").scrollIntoViewIfNeeded();
    assert((await pm.locator("[data-testid=perm-screenRecording]").innerText()).includes("then restart postgrad"), "Settings shows the same instruction");
    await shot(pm, `25-no-permission-settings-${theme}`);
    assert((await pm.locator("[data-testid=sr-banner]").count()) === 0, "the banner is only on Graph and Inbox");
    // restart: the mock reloads the page, and the permission then reads as granted
    await pm.locator("[data-testid=perm-screenRecording] [data-testid=sr-restart]").click();
    await pm.waitForSelector('[data-testid=perm-screenRecording][data-granted="true"]');
    await pm.locator("[data-nav=graph]").click();
    await waitGraph(pm, 800);
    assert((await pm.locator("[data-testid=sr-banner]").count()) === 0, "no banner once the permission is granted");
    await pm.locator("[data-testid=rail-capture]").click();
    await pm.locator('[data-testid=toast][data-tone="ok"]').waitFor();
    assert((await pm.locator("[data-testid=toast][data-fix]").count()) === 0, "captures work without a notice after the restart");
    await pm.context().close();

    // Settings before anything was requested: one primary "Grant access" button
    await open(sc, "#/settings", "?mock=no-permission");
    await sc.waitForSelector('[data-testid=perm-screenRecording][data-granted="false"] [data-testid=sr-grant]');
    await sc.locator("[data-testid=perm-screenRecording]").scrollIntoViewIfNeeded();
    await shot(sc, `52-permission-settings-grant-${theme}`);
    await sc.context().close();

    // ── Smallest supported window ────────────────────────────────────────────────────
    const sm = await newPage(theme, { width: 900, height: 600 });
    await open(sm, "#/graph?note=concepts%2Froman-republic");
    await waitGraph(sm, 2200);
    await waitTitle(sm, "Roman Republic");
    await shot(sm, `26-small-graph-note-${theme}`);
    await sm.locator("[data-nav=review]").click();
    await sm.waitForSelector("[data-testid=review-card]");
    await sm.keyboard.press("Space");
    await sm.waitForTimeout(300);
    await shot(sm, `27-small-review-${theme}`);
    await sm.locator("[data-nav=inbox]").click();
    await sm.waitForSelector("[data-testid=inbox-screen]");
    await sm.waitForTimeout(300);
    await shot(sm, `28-small-inbox-${theme}`);
    await sm.locator("[data-nav=settings]").click();
    await sm.waitForSelector("[data-testid=settings-screen]");
    await shot(sm, `29-small-settings-${theme}`);
    await sm.locator("[data-nav=tutor]").click();
    await sm.waitForSelector("[data-testid=tutor-conversation] [data-role=tutor][data-message]");
    assert((await sm.locator("[data-testid=skill-map]").count()) === 0, "skill map is collapsed in a small window");
    await sm.waitForTimeout(300);
    await shot(sm, `53-small-tutor-${theme}`);
    await sm.locator("[data-testid=skill-map-toggle]").click();
    await sm.waitForSelector("[data-testid=skill-map-drawer] [data-skill]");
    await sm.waitForTimeout(250);
    await shot(sm, `54-small-tutor-skill-map-${theme}`);
    const noOverflow = async (what) => {
      const overflow = await sm.evaluate(() => {
        const page = document.documentElement.scrollWidth > window.innerWidth || document.documentElement.scrollHeight > window.innerHeight;
        // nothing inside the Tutor screen may be wider than its column either
        const inner = [...document.querySelectorAll("[data-testid=tutor-screen] *")].filter((el) => el.getBoundingClientRect().right > window.innerWidth + 0.5).length;
        return page || inner > 0;
      });
      assert(!overflow, `no overflow at 900×600 on ${what}`);
    };
    await noOverflow("tutor with the skill map open");
    await sm.locator('button[aria-label="Close skill map"]').click();
    await sm.locator("[data-testid=new-session]").click();
    await sm.waitForSelector("[data-testid=tutor-new]");
    await shot(sm, `55-small-tutor-new-${theme}`);
    await noOverflow("the new-session form");
    for (const s of ["graph", "review", "tutor", "inbox", "settings"]) {
      await sm.locator(`[data-nav=${s}]`).click();
      await sm.waitForTimeout(150);
      await noOverflow(s);
    }
    await sm.context().close();
  }

  await cleanup();

  console.log(`\n${shots.length} screenshots written to ${path.relative(process.cwd(), OUT) || "."}/`);
  if (problems.length) {
    console.error(`\n${problems.length} console/page problem(s):`);
    for (const p of problems) console.error("  " + p);
    process.exit(1);
  }
  console.log("no console errors, no page errors, all assertions passed");
}

run().catch(async (e) => {
  console.error(`\nFAILED: ${e.stack || e}`);
  await cleanup();
  process.exit(1);
});
