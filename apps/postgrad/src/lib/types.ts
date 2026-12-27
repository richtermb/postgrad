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
  /** 0–5: the highest level any tutor session recorded for this note; null if never tutored. */
  mastery: number | null;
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
  /** 0–5: the highest level any tutor session recorded for this note; null if never tutored. */
  mastery: number | null;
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

// ── Tutor ───────────────────────────────────────────────────────────────────────────────

/** One subskill of a tutor session. `level` is 0–5; `note` is a vault note id or null. */
export type TutorSkill = { name: string; level: number; note: string | null; focus: boolean };

export type TutorStatus = "idle" | "thinking" | "failed";

export type TutorSession = {
  id: string;
  title: string;
  topic: string;
  noteIds: string[];
  agent: AgentKind;
  createdAt: string;
  updatedAt: string;
  status: TutorStatus;
  targetLevel: number;
  skills: TutorSkill[];
  /** 0..1 */
  overall: number;
  completed: boolean;
  error: string | null;
};

export type TutorMessage = { id: string; role: "user" | "tutor"; /** Markdown */ text: string; createdAt: string };

export type TutorStartArgs = { topic: string | null; noteIds: string[]; targetLevel: number | null };

export type NoticeAction = "grantScreenRecording";

export type EventMap = {
  "capture:created": Capture;
  "capture:updated": Capture;
  "capture:deleted": { id: string };
  "capture:notice": { kind: string; message: string; action?: NoticeAction | null };
  "settings:changed": Settings;
  "agent:run": AgentRun;
  "agent:log": { runId: string; line: string };
  "vault:changed": null;
  "shake:progress": { progress: number };
  "shake:triggered": null;
  /** Any change of a session's status, skills or completion. */
  "tutor:session": TutorSession;
  /** `text` is the cumulative text so far of the tutor message being generated: replace, don't append. */
  "tutor:delta": { sessionId: string; messageId: string; text: string };
  /** A final message (user or tutor). Supersedes any in-progress delta with the same message id. */
  "tutor:message": { sessionId: string; message: TutorMessage };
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
  /** Newest first. */
  tutorListSessions(): Promise<TutorSession[]>;
  /** Returns at once with status "thinking"; the tutor's first message arrives by events. */
  tutorStart(args: TutorStartArgs): Promise<TutorSession>;
  tutorGetSession(id: string): Promise<{ session: TutorSession; messages: TutorMessage[] }>;
  /** Resolves with the user's message; the reply arrives by events. Rejects while a turn is running. */
  tutorSend(id: string, text: string): Promise<TutorMessage>;
  tutorCancel(id: string): Promise<void>;
  tutorDeleteSession(id: string): Promise<void>;
  /** Quit and reopen the app (macOS applies a Screen Recording grant only after a restart). */
  restartApp(): Promise<void>;
  /** Subscribe to a backend event. Returns an unsubscribe function. */
  on<E extends EventName>(event: E, handler: (payload: EventMap[E]) => void): () => void;
  /** A URL usable in <img src> for a capture's screenshot, or null if it has none. */
  screenshotSrc(capture: Capture): string | null;
}
