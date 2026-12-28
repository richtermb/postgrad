import { convertFileSrc, invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type { Backend, EventMap, EventName } from "./types";

/** Real backend: thin, typed wrappers over the Tauri commands. */
export const tauriBackend: Backend = {
  getSettings: () => invoke("get_settings"),
  setSettings: (settings) => invoke("set_settings", { settings }),
  getStatus: () => invoke("get_status"),
  requestPermission: (kind) => invoke("request_permission", { kind }),
  openVaultFolder: () => invoke("open_vault_folder"),
  openNoteExternal: (id) => invoke("open_note_external", { id }),
  captureNow: () => invoke("capture_now"),
  listCaptures: () => invoke("list_captures"),
  deleteCapture: (id) => invoke("delete_capture", { id }),
  retryCapture: (id) => invoke("retry_capture", { id }),
  processInbox: () => invoke("process_inbox"),
  reorganize: () => invoke("reorganize"),
  cancelAgentRun: () => invoke("cancel_agent_run"),
  listAgentRuns: () => invoke("list_agent_runs"),
  getAgentLog: (runId) => invoke("get_agent_log", { runId }),
  getGraph: () => invoke("get_graph"),
  getNote: (id) => invoke("get_note", { id }),
  searchNotes: (query) => invoke("search_notes", { query }),
  listDueCards: (limit) => invoke("list_due_cards", { limit }),
  gradeCard: (cardId, rating) => invoke("grade_card", { cardId, rating }),
  getReviewStats: () => invoke("get_review_stats"),
  tutorListSessions: () => invoke("tutor_list_sessions"),
  tutorStart: ({ kind, topic, noteIds, targetLevel }) => invoke("tutor_start", { kind, topic, noteIds, targetLevel }),
  tutorGetSession: (id) => invoke("tutor_get_session", { id }),
  tutorSend: (id, text, contextNoteIds) => invoke("tutor_send", { id, text, contextNoteIds }),
  tutorCancel: (id) => invoke("tutor_cancel", { id }),
  tutorDeleteSession: (id) => invoke("tutor_delete_session", { id }),
  restartApp: () => invoke("restart_app"),

  on<E extends EventName>(event: E, handler: (payload: EventMap[E]) => void) {
    let cancelled = false;
    let unlisten: (() => void) | null = null;
    void listen<EventMap[E]>(event, (e) => handler(e.payload)).then((fn) => {
      if (cancelled) fn();
      else unlisten = fn;
    });
    return () => {
      cancelled = true;
      unlisten?.();
    };
  },

  screenshotSrc: (capture) => (capture.screenshotPath ? convertFileSrc(capture.screenshotPath) : null),
};
