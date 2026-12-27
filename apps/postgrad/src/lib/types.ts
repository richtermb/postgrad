// Mirrors the Tauri backend contract. Keep in sync with the Rust side.

export type AgentKind = "claude" | "codex";
export type ShakeSensitivity = "low" | "medium" | "high";
export type PermissionKind = "screenRecording" | "accessibility";
export type NoteKind = "concept" | "source" | "other";
export type Rating = 1 | 2 | 3 | 4;

export type Settings = {
  vaultPath: string;
  agent: "auto" | AgentKind;
  agentWebAccess: boolean;
  shakeEnabled: boolean;
  shakeSensitivity: ShakeSensitivity;
  shakeSeconds: number;
  autoProcess: boolean;
  newCardsPerDay: number;
};

export type Status = {
  permissions: { screenRecording: boolean; accessibility: boolean };
  agents: { claude: string | null; codex: string | null };
  activeAgent: AgentKind | null;
  listening: boolean;
  vaultPath: string;
};

export type CaptureStatus = "pending" | "processing" | "processed" | "failed";

export type Capture = {
  id: string;
  capturedAt: string;
  title: string;
  app: string;
  url: string | null;
  documentPath: string | null;
  screenshotPath: string | null;
  chars: number;
  status: CaptureStatus;
  error: string | null;
};

export type GraphNode = {
  id: string;
  title: string;
  kind: NoteKind;
  tags: string[];
  cardCount: number;
  dueCards: number;
  degree: number;
};
export type GraphEdge = { source: string; target: string };
export type Graph = { nodes: GraphNode[]; edges: GraphEdge[] };

export type CardState = "new" | "learning" | "review" | "relearning";

export type Card = {
  id: string;
  noteId: string;
  noteTitle: string;
  question: string;
  answer: string;
  due: string | null;
  state: CardState;
  reps: number;
  lapses: number;
  intervalDays: number;
};

export type NoteRef = { id: string; title: string };

export type Note = {
  id: string;
  title: string;
  kind: NoteKind;
  path: string;
  markdown: string;
  frontmatter: Record<string, unknown>;
  links: NoteRef[];
  backlinks: NoteRef[];
  cards: Card[];
};

export type ReviewStats = {
  dueNow: number;
  newAvailable: number;
  reviewedToday: number;
  totalCards: number;
  streakDays: number;
};

export type AgentRunStatus = "running" | "succeeded" | "failed" | "cancelled";

export type AgentRun = {
  id: string;
  kind: "ingest" | "reorganize";
  startedAt: string;
  finishedAt: string | null;
  status: AgentRunStatus;
  agent: AgentKind;
  captureIds: string[];
  summary: string | null;
  error: string | null;
};

export type SearchHit = { id: string; title: string; kind: string; snippet: string };

export type EventMap = {
  "capture:created": Capture;
  "capture:updated": Capture;
  "capture:deleted": { id: string };
  "capture:notice": { kind: string; message: string };
  "settings:changed": Settings;
  "agent:run": AgentRun;
  "agent:log": { runId: string; line: string };
  "vault:changed": null;
  "shake:progress": { progress: number };
  "shake:triggered": null;
};
export type EventName = keyof EventMap;

/** The single surface the UI talks to; implemented by the Tauri bridge and by the mock. */
export interface Backend {
  getSettings(): Promise<Settings>;
  setSettings(settings: Settings): Promise<Settings>;
  getStatus(): Promise<Status>;
  requestPermission(kind: PermissionKind): Promise<void>;
  openVaultFolder(): Promise<void>;
  openNoteExternal(id: string): Promise<void>;
  captureNow(): Promise<Capture>;
  listCaptures(): Promise<Capture[]>;
  deleteCapture(id: string): Promise<void>;
  retryCapture(id: string): Promise<Capture>;
  processInbox(): Promise<AgentRun>;
  reorganize(): Promise<AgentRun>;
  cancelAgentRun(): Promise<void>;
  listAgentRuns(): Promise<AgentRun[]>;
  getAgentLog(runId: string): Promise<string>;
  getGraph(): Promise<Graph>;
  getNote(id: string): Promise<Note>;
  searchNotes(query: string): Promise<SearchHit[]>;
  listDueCards(limit: number): Promise<Card[]>;
  gradeCard(cardId: string, rating: Rating): Promise<Card>;
  getReviewStats(): Promise<ReviewStats>;
  /** Subscribe to a backend event. Returns an unsubscribe function. */
  on<E extends EventName>(event: E, handler: (payload: EventMap[E]) => void): () => void;
  /** A URL usable in <img src> for a capture's screenshot, or null if it has none. */
  screenshotSrc(capture: Capture): string | null;
}
