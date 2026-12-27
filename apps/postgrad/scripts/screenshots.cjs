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

    await open(sc, "#/settings", "?mock=no-permission");
    await sc.waitForSelector('[data-testid=perm-screenRecording][data-granted="false"]');
    await sc.locator("[data-testid=perm-screenRecording]").scrollIntoViewIfNeeded();
    await shot(sc, `25-no-permission-settings-${theme}`);
    await sc.locator("[data-testid=rail-capture]").click();
    await sc.locator('[data-testid=toast][data-tone="error"]').waitFor();
    await sc.locator("[data-testid=perm-screenRecording] button").click();
    await sc.waitForSelector('[data-testid=perm-screenRecording][data-granted="true"]');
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
    for (const s of ["graph", "review", "inbox", "settings"]) {
      await sm.locator(`[data-nav=${s}]`).click();
      await sm.waitForTimeout(150);
      const overflow = await sm.evaluate(() => document.documentElement.scrollWidth > window.innerWidth || document.documentElement.scrollHeight > window.innerHeight);
      assert(!overflow, `no page overflow at 900×600 on ${s}`);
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
