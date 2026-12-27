import { Check, FolderOpen, RefreshCw, Shuffle, TriangleAlert } from "lucide-react";
import { useEffect, useState, type ReactNode } from "react";
import { RESTART_HINT, ScreenRecordingActions } from "../components/ScreenRecordingFix";
import { Button, Pill, Segmented, Spinner, Toggle } from "../components/ui";
import { api } from "../lib/api";
import { useApp } from "../lib/store";
import type { PermissionKind, Settings, ShakeSensitivity } from "../lib/types";
import { agentName } from "./InboxScreen";

export function SettingsScreen({ onGoToInbox }: { onGoToInbox: () => void }) {
  const { settings, status, runs, saveSettings, attempt, refreshStatus, screenRecordingRequested } = useApp();
  const [requesting, setRequesting] = useState<PermissionKind | null>(null);
  const running = runs.some((r) => r.status === "running");

  if (!settings || !status) {
    return (
      <div className="flex h-full flex-1 items-center justify-center gap-2 text-muted">
        <Spinner /> Loading settings…
      </div>
    );
  }

  const request = async (kind: PermissionKind) => {
    setRequesting(kind);
    await attempt("Could not request the permission", () => api.requestPermission(kind));
    await refreshStatus().catch(() => undefined);
    setRequesting(null);
  };

  const reorganize = async () => {
    const run = await attempt("Could not start reorganizing", () => api.reorganize());
    if (run) onGoToInbox();
  };

  const agentOptions: { value: Settings["agent"]; label: string; disabled?: boolean }[] = [
    { value: "auto", label: "Auto" },
    { value: "claude", label: "Claude Code" },
    { value: "codex", label: "Codex" },
  ];

  return (
    <div className="flex h-full min-w-0 flex-1 flex-col bg-bg" data-testid="settings-screen">
      <header className="flex h-11 shrink-0 items-center border-b border-line px-5">
        <h1 className="text-[13px] font-semibold">Settings</h1>
      </header>
      <div className="min-h-0 flex-1 overflow-y-auto">
        <div className="mx-auto flex w-full max-w-[720px] flex-col gap-8 px-6 py-7">
          <Group title="Vault" description="Your notes are plain Markdown files. Open the folder in Obsidian or any editor; postgrad picks up changes.">
            <Row label="Folder" hint={<span className="block truncate font-mono text-[12px]" title={settings.vaultPath} data-testid="vault-path">{settings.vaultPath}</span>}>
              <Button icon={<FolderOpen className="h-3.5 w-3.5" />} onClick={() => void attempt("Could not open the vault folder", () => api.openVaultFolder())} data-testid="open-vault">
                Open folder
              </Button>
            </Row>
            <Row label="Reorganize vault" hint="Ask the agent to merge duplicate notes, add missing links between related notes and tidy tags.">
              <Button icon={running ? <Spinner /> : <Shuffle className="h-3.5 w-3.5" />} onClick={() => void reorganize()} disabled={running || !status.activeAgent} data-testid="reorganize">
                {running ? "Agent is running…" : "Reorganize"}
              </Button>
            </Row>
          </Group>

          <Group title="Agent" description="The local CLI that reads each capture and writes your notes and flashcards.">
            <Row
              label="Use"
              hint={
                status.activeAgent
                  ? settings.agent === "auto"
                    ? `Auto picks ${agentName(status.activeAgent)}.`
                    : `Using ${agentName(status.activeAgent)}.`
                  : settings.agent === "auto"
                    ? "Neither CLI was found on this Mac."
                    : `${agentName(settings.agent)} was not found on this Mac.`
              }
            >
              <Segmented label="Agent" value={settings.agent} options={agentOptions} onChange={(agent) => void saveSettings({ agent })} />
            </Row>
            <div className="flex flex-col gap-1.5 px-4 py-3">
              <AgentPath name="Claude Code" path={status.agents.claude} install="npm install -g @anthropic-ai/claude-code" active={status.activeAgent === "claude"} />
              <AgentPath name="Codex" path={status.agents.codex} install="npm install -g @openai/codex" active={status.activeAgent === "codex"} />
            </div>
            <Row label="Web access" hint="Let the agent open the page you captured and look things up, so notes are complete rather than limited to what was on screen.">
              <Toggle label="Agent web access" checked={settings.agentWebAccess} onChange={(agentWebAccess) => void saveSettings({ agentWebAccess })} />
            </Row>
            <Row label="Process captures automatically" hint="Start the agent as soon as a capture arrives instead of waiting for Process now.">
              <Toggle label="Process captures automatically" checked={settings.autoProcess} onChange={(autoProcess) => void saveSettings({ autoProcess })} />
            </Row>
          </Group>

          <Group title="Capture" description="postgrad never records in the background. A capture happens only when you shake the mouse or press Capture now.">
            <Row label="Shake to capture" hint={status.listening ? "Listening for a mouse shake." : settings.shakeEnabled ? "Not listening — Screen Recording permission is needed." : "Off. Use Capture now instead."}>
              <Toggle label="Shake to capture" checked={settings.shakeEnabled} onChange={(shakeEnabled) => void saveSettings({ shakeEnabled })} />
            </Row>
            <Row label="Sensitivity" hint="Low needs a bigger, more deliberate shake. High triggers on small movements.">
              <Segmented<ShakeSensitivity>
                label="Shake sensitivity"
                value={settings.shakeSensitivity}
                options={[
                  { value: "low", label: "Low", disabled: !settings.shakeEnabled },
                  { value: "medium", label: "Medium", disabled: !settings.shakeEnabled },
                  { value: "high", label: "High", disabled: !settings.shakeEnabled },
                ]}
                onChange={(shakeSensitivity) => void saveSettings({ shakeSensitivity })}
              />
            </Row>
            <Row label="Shake for" hint="How long you need to keep shaking before the capture fires.">
              <NumberField
                label="Shake seconds"
                value={settings.shakeSeconds}
                min={0.5}
                max={10}
                step={0.5}
                suffix="s"
                disabled={!settings.shakeEnabled}
                onCommit={(shakeSeconds) => void saveSettings({ shakeSeconds })}
              />
            </Row>
          </Group>

          <Group title="Review">
            <Row label="New cards per day" hint="The most never-seen cards introduced in a day. Due reviews are always shown.">
              <NumberField label="New cards per day" value={settings.newCardsPerDay} min={0} max={200} step={1} integer onCommit={(newCardsPerDay) => void saveSettings({ newCardsPerDay })} />
            </Row>
          </Group>

          <Group title="Permissions" description="Granted in macOS System Settings › Privacy & Security. Screen Recording takes effect after postgrad restarts.">
            <Permission
              name="Screen Recording"
              required
              granted={status.permissions.screenRecording}
              why={
                !status.permissions.screenRecording && screenRecordingRequested
                  ? RESTART_HINT
                  : "Needed to take the screenshot of what you are reading. macOS applies it after postgrad restarts."
              }
              action={<ScreenRecordingActions />}
              testid="perm-screenRecording"
            />
            <Permission
              name="Accessibility"
              granted={status.permissions.accessibility}
              why="Optional. Lets postgrad read the window title and page URL, which gives the agent better hints about the topic."
              busy={requesting === "accessibility"}
              onRequest={() => void request("accessibility")}
              testid="perm-accessibility"
            />
            <div className="px-4 py-2.5">
              <Button size="sm" variant="ghost" icon={<RefreshCw className="h-3 w-3" />} onClick={() => void refreshStatus().catch(() => undefined)}>
                Check again
              </Button>
            </div>
          </Group>
        </div>
      </div>
    </div>
  );
}

function Group({ title, description, children }: { title: string; description?: string; children: ReactNode }) {
  return (
    <section aria-label={title}>
      <h2 className="text-[14px] font-semibold">{title}</h2>
      {description && <p className="mt-0.5 max-w-[60ch] text-[12.5px] leading-relaxed text-muted">{description}</p>}
      <div className="mt-3 divide-y divide-line rounded-lg border border-line bg-surface">{children}</div>
    </section>
  );
}

function Row({ label, hint, children }: { label: string; hint?: ReactNode; children: ReactNode }) {
  return (
    <div className="flex items-center gap-6 px-4 py-3">
      <div className="min-w-0 flex-1">
        <div className="text-[13px] font-medium text-fg">{label}</div>
        {hint && <div className="mt-0.5 text-[12.5px] leading-snug text-muted">{hint}</div>}
      </div>
      {children}
    </div>
  );
}

function AgentPath({ name, path, install, active }: { name: string; path: string | null; install: string; active: boolean }) {
  return (
    <div className="flex min-w-0 items-center gap-2 text-[12.5px]" data-agent={name} data-found={path !== null}>
      <span className={`h-1.5 w-1.5 shrink-0 rounded-full ${path ? "bg-ok" : "bg-line-strong"}`} aria-hidden="true" />
      <span className="w-[5.5rem] shrink-0 text-fg">{name}</span>
      {path ? (
        <span className="min-w-0 truncate font-mono text-[12px] text-muted" title={path}>
          {path}
        </span>
      ) : (
        <span className="min-w-0 truncate text-muted">
          Not found. Install with <code className="font-mono text-[12px] text-fg select-all">{install}</code>
        </span>
      )}
      {active && <Pill tone="accent" className="ml-auto">In use</Pill>}
    </div>
  );
}

function Permission({
  name,
  required,
  granted,
  why,
  busy,
  onRequest,
  action,
  testid,
}: {
  name: string;
  required?: boolean;
  granted: boolean;
  why: string;
  busy?: boolean;
  onRequest?: () => void;
  /** Replaces the default "Grant…" button. */
  action?: ReactNode;
  testid: string;
}) {
  return (
    <div className="flex flex-wrap items-center gap-x-6 gap-y-2.5 px-4 py-3" data-testid={testid} data-granted={granted}>
      <div className="min-w-[17rem] flex-1">
        <div className="flex items-center gap-2 text-[13px] font-medium text-fg">
          {name}
          <span className="text-[11.5px] font-normal text-faint">{required ? "Required" : "Optional"}</span>
        </div>
        <div className="mt-0.5 text-[12.5px] leading-snug text-muted">{why}</div>
      </div>
      {granted ? (
        <Pill tone="ok">
          <Check className="h-3 w-3" strokeWidth={2.5} /> Granted
        </Pill>
      ) : (
        <div className="flex shrink-0 flex-wrap items-center justify-end gap-2">
          <Pill tone={required ? "danger" : "warn"}>
            <TriangleAlert className="h-3 w-3" /> Not granted
          </Pill>
          {action ?? (
            <Button variant={required ? "primary" : "default"} onClick={onRequest} disabled={busy} icon={busy ? <Spinner /> : undefined}>
              Grant…
            </Button>
          )}
        </div>
      )}
    </div>
  );
}

function NumberField({
  label,
  value,
  min,
  max,
  step,
  suffix,
  integer,
  disabled,
  onCommit,
}: {
  label: string;
  value: number;
  min: number;
  max: number;
  step: number;
  suffix?: string;
  integer?: boolean;
  disabled?: boolean;
  onCommit: (v: number) => void;
}) {
  const [text, setText] = useState(String(value));
  useEffect(() => setText(String(value)), [value]);
  const commit = () => {
    let n = Number(text);
    if (!Number.isFinite(n) || text.trim() === "") {
      setText(String(value));
      return;
    }
    n = Math.min(max, Math.max(min, integer ? Math.round(n) : Math.round(n / step) * step));
    setText(String(n));
    if (n !== value) onCommit(n);
  };
  return (
    <label className={`flex h-7.5 shrink-0 items-center rounded-md border border-line-strong bg-bg pr-2 focus-within:border-accent ${disabled ? "opacity-45" : ""}`}>
      <input
        type="number"
        inputMode="decimal"
        aria-label={label}
        value={text}
        min={min}
        max={max}
        step={step}
        disabled={disabled}
        onChange={(e) => setText(e.target.value)}
        onBlur={commit}
        onKeyDown={(e) => {
          if (e.key === "Enter") e.currentTarget.blur();
        }}
        className="h-full w-16 bg-transparent px-2 text-right text-[13px] tabular-nums outline-none"
      />
      {suffix && <span className="text-[12px] text-faint">{suffix}</span>}
    </label>
  );
}
