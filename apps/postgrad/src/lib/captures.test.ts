import { describe, expect, it } from "vitest";
import { captureMeta, captureNotes, captureTitle, captureToastBody, hasTitle, joinMeta, metaParts } from "./captures";
import type { Capture } from "./types";

const NOW = Date.parse("2026-12-27T15:00:00Z");
const cap = (over: Partial<Capture> = {}): Capture => ({
  id: "c1",
  capturedAt: new Date(NOW - 15 * 60_000).toISOString(),
  title: "Hugo Chávez",
  app: "Safari",
  url: "https://en.wikipedia.org/wiki/Hugo_Ch%C3%A1vez",
  documentPath: null,
  screenshotPath: null,
  chars: 100,
  status: "processed",
  error: null,
  notes: [],
  ...over,
});

describe("meta line", () => {
  it("skips empty parts so no separator is left dangling", () => {
    expect(joinMeta(["Safari", "en.wikipedia.org", "15m ago"])).toBe("Safari · en.wikipedia.org · 15m ago");
    expect(joinMeta(["", null, "15m ago"])).toBe("15m ago");
    expect(joinMeta(["  ", undefined, false, " Preview ", ""])).toBe("Preview");
    expect(joinMeta([])).toBe("");
    expect(joinMeta(["a", "b"], " / ")).toBe("a / b");
    expect(metaParts([" a ", "", "b"])).toEqual(["a", "b"]);
  });

  it("builds a capture's meta line from what is known", () => {
    expect(captureMeta(cap(), NOW).map((p) => [p.kind, p.text])).toEqual([
      ["app", "Safari"],
      ["host", "en.wikipedia.org"],
      ["time", "15m ago"],
    ]);
    // The case from the bug report: no app, no URL — just the time, with nothing in front of it.
    expect(captureMeta(cap({ app: "", url: null }), NOW).map((p) => p.text)).toEqual(["15m ago"]);
    expect(captureMeta(cap({ app: "  ", url: "not a url" }), NOW).map((p) => p.kind)).toEqual(["time"]);
    // A document stands in for the site; a URL wins when both are known.
    expect(captureMeta(cap({ app: "Preview", url: null, documentPath: "/Users/you/Downloads/paper.pdf" }), NOW).map((p) => [p.kind, p.text])).toEqual([
      ["app", "Preview"],
      ["document", "paper.pdf"],
      ["time", "15m ago"],
    ]);
    expect(captureMeta(cap({ documentPath: "/x/y.pdf" }), NOW).map((p) => p.kind)).toEqual(["app", "host", "time"]);
    expect(captureMeta(cap({ app: "", url: null, capturedAt: "garbage" }), NOW)).toEqual([]);
  });
});

describe("capture titles", () => {
  it("treats an empty title and the backend's stand-in as no title", () => {
    expect(hasTitle({ title: "Hugo Chávez" })).toBe(true);
    for (const t of ["", "   ", "Untitled capture", "untitled capture "]) expect(hasTitle({ title: t }), JSON.stringify(t)).toBe(false);
  });

  it("shows the agent's title, or a placeholder that says whether one is still coming", () => {
    expect(captureTitle(cap())).toEqual({ text: "Hugo Chávez", placeholder: false });
    expect(captureTitle(cap({ title: "", status: "pending" }))).toEqual({ text: "Waiting to be titled…", placeholder: true });
    expect(captureTitle(cap({ title: "Untitled capture", status: "processing" }))).toEqual({ text: "Waiting to be titled…", placeholder: true });
    expect(captureTitle(cap({ title: "", status: "processed" }))).toEqual({ text: "Untitled capture", placeholder: true });
    expect(captureTitle(cap({ title: "Untitled capture", status: "failed" }))).toEqual({ text: "Untitled capture", placeholder: true });
  });

  it("never announces a capture as “Untitled capture”", () => {
    expect(captureToastBody(cap())).toBe("Hugo Chávez");
    expect(captureToastBody(cap({ title: "Untitled capture" }))).toBe("From Safari · en.wikipedia.org");
    expect(captureToastBody(cap({ title: "", url: null }))).toBe("From Safari");
    expect(captureToastBody(cap({ title: "", app: "", url: null }))).toBe("Screenshot saved");
  });
});

describe("notes a capture produced", () => {
  const nodes = [
    { id: "concepts/a", title: "A" },
    { id: "concepts/b", title: "B (retitled)" },
  ];
  it("lists the ones still in the vault, once each, with their current titles", () => {
    expect(captureNotes(cap({ notes: ["concepts/b", "concepts/gone", "concepts/a", "concepts/b"] }), nodes)).toEqual([
      { id: "concepts/b", title: "B (retitled)" },
      { id: "concepts/a", title: "A" },
    ]);
    expect(captureNotes(cap(), nodes)).toEqual([]);
    // A backend that predates the field sends none.
    expect(captureNotes({ notes: undefined as unknown as string[] }, nodes)).toEqual([]);
  });
});
