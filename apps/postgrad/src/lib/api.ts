import { createMockBackend, type MockBackend, type MockScenario } from "./mock/backend";
import { tauriBackend } from "./tauri";
import type { Backend } from "./types";

/**
 * The one place the UI gets its backend from. Inside the Tauri webview this is the real
 * command bridge; in a plain browser (dev server, preview, tests, screenshots) it is an
 * in-memory mock with a sample vault.
 *
 * Mock scenarios, selected with `?mock=<name>`: default, empty, no-agent, no-permission,
 * tutor-fail, legacy (a vault from before provenance moved onto notes: it has "source" notes). `?speed=<n>` scales the mock's simulated latencies (0 = immediate).
 */

export const isTauri = typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

declare global {
  interface Window {
    /** Present only in mock mode; lets scripts emit backend events (e.g. shake progress). */
    __postgradMock?: MockBackend;
  }
}

function mockScenario(): MockScenario {
  if (typeof window === "undefined") return "default";
  const v = new URLSearchParams(window.location.search).get("mock");
  return v === "empty" || v === "no-agent" || v === "no-permission" || v === "tutor-fail" || v === "legacy" ? v : "default";
}

function mockSpeed(): number | undefined {
  if (typeof window === "undefined") return undefined;
  const v = new URLSearchParams(window.location.search).get("speed");
  const n = v === null ? NaN : Number(v);
  return Number.isFinite(n) && n >= 0 ? n : undefined;
}

function makeBackend(): Backend {
  if (isTauri) return tauriBackend;
  const mock = createMockBackend({ scenario: mockScenario(), speed: mockSpeed() });
  if (typeof window !== "undefined") window.__postgradMock = mock;
  return mock;
}

export const api: Backend = makeBackend();
export type * from "./types";
