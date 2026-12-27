import { Camera, GraduationCap, Inbox, MessagesSquare, Monitor, Moon, Network, Settings as SettingsIcon, Sun } from "lucide-react";
import type { ReactNode } from "react";
import type { Screen } from "../lib/router";
import type { ThemePref } from "../lib/theme";
import { useTutor } from "../lib/tutorStore";
import { cx, Spinner } from "./ui";

type Props = {
  screen: Screen;
  onNavigate: (s: Screen) => void;
  dueCount: number;
  pendingCount: number;
  agentRunning: boolean;
  listening: boolean;
  shakeEnabled: boolean;
  themePref: ThemePref;
  onCycleTheme: () => void;
  onCapture: () => void;
  capturing: boolean;
};

const mod = typeof navigator !== "undefined" && /Mac|iPhone|iPad/.test(navigator.platform) ? "⌘" : "Ctrl+";

/** A spinner on the Tutor entry while any session is waiting for the tutor's reply. */
function TutorBadge() {
  const thinking = useTutor((s) => s.sessions.some((x) => x.status === "thinking"));
  if (!thinking) return null;
  return (
    <span data-testid="tutor-badge" className="absolute -top-1.5 left-[13px] inline-flex h-4 w-4 items-center justify-center rounded-full bg-surface text-accent">
      <Spinner className="h-3 w-3" />
    </span>
  );
}

export function Rail(p: Props) {
  const items: { screen: Screen; label: string; icon: ReactNode; badge?: ReactNode; key: string }[] = [
    { screen: "graph", label: "Graph", icon: <Network className="h-[18px] w-[18px]" />, key: "1" },
    {
      screen: "review",
      label: "Review",
      icon: <GraduationCap className="h-[18px] w-[18px]" />,
      key: "2",
      badge:
        p.dueCount > 0 ? (
          <span data-testid="due-badge" className="absolute -top-1.5 left-[13px] inline-flex h-4 min-w-4 items-center justify-center rounded-full bg-accent px-1 text-[10px] leading-none font-semibold text-accent-fg">
            {p.dueCount > 99 ? "99+" : p.dueCount}
          </span>
        ) : null,
    },
    { screen: "tutor", label: "Tutor", icon: <MessagesSquare className="h-[18px] w-[18px]" />, key: "3", badge: <TutorBadge /> },
    {
      screen: "inbox",
      label: "Inbox",
      icon: <Inbox className="h-[18px] w-[18px]" />,
      key: "4",
      badge: p.agentRunning ? (
        <span className="absolute -top-1.5 left-[13px] inline-flex h-4 w-4 items-center justify-center rounded-full bg-surface text-accent">
          <Spinner className="h-3 w-3" />
        </span>
      ) : p.pendingCount > 0 ? (
        <span data-testid="pending-badge" className="absolute -top-1.5 left-[13px] inline-flex h-4 min-w-4 items-center justify-center rounded-full border border-line-strong bg-raised px-1 text-[10px] leading-none font-semibold text-fg">
          {p.pendingCount}
        </span>
      ) : null,
    },
    { screen: "settings", label: "Settings", icon: <SettingsIcon className="h-[18px] w-[18px]" />, key: "5" },
  ];
  const ThemeIcon = p.themePref === "dark" ? Moon : p.themePref === "light" ? Sun : Monitor;
  const listenLabel = !p.shakeEnabled ? "Shake to capture is off" : p.listening ? "Listening for a mouse shake" : "Not listening — Screen Recording permission needed";

  return (
    <nav aria-label="Main" className="flex h-full w-[60px] shrink-0 flex-col items-center border-r border-line bg-surface py-2.5">
      <div className="mb-2 flex h-7 w-7 items-center justify-center rounded-md bg-accent text-[13px] font-bold text-accent-fg" aria-hidden="true">
        p
      </div>
      <ul className="flex flex-col gap-0.5">
        {items.map((it) => {
          const active = p.screen === it.screen;
          return (
            <li key={it.screen}>
              <button
                type="button"
                onClick={() => p.onNavigate(it.screen)}
                aria-current={active ? "page" : undefined}
                title={`${it.label} (${mod}${it.key})`}
                data-nav={it.screen}
                className={cx(
                  "flex w-[52px] flex-col items-center gap-0.5 rounded-lg py-1.5 transition-colors",
                  active ? "bg-accent-soft text-accent" : "text-muted hover:bg-hover hover:text-fg",
                )}
              >
                <span className="relative">
                  {it.icon}
                  {it.badge}
                </span>
                <span className="text-[10px] leading-tight font-medium">{it.label}</span>
              </button>
            </li>
          );
        })}
      </ul>

      <div className="mt-auto flex flex-col items-center gap-1">
        <span title={listenLabel} aria-label={listenLabel} role="img" data-testid="listening-dot" className="mb-1 flex h-5 w-5 items-center justify-center">
          <span className={cx("h-2 w-2 rounded-full", !p.shakeEnabled ? "bg-line-strong" : p.listening ? "animate-pulse-dot bg-ok" : "bg-warn")} />
        </span>
        <button
          type="button"
          onClick={p.onCapture}
          disabled={p.capturing}
          title="Capture what is on screen now"
          aria-label="Capture now"
          data-testid="rail-capture"
          className="flex h-8 w-8 items-center justify-center rounded-lg text-muted transition-colors hover:bg-hover hover:text-fg disabled:opacity-50"
        >
          {p.capturing ? <Spinner /> : <Camera className="h-[18px] w-[18px]" />}
        </button>
        <button
          type="button"
          onClick={p.onCycleTheme}
          title={`Theme: ${p.themePref} (click to change)`}
          aria-label={`Theme: ${p.themePref}. Click to change.`}
          data-testid="theme-toggle"
          className="flex h-8 w-8 items-center justify-center rounded-lg text-muted transition-colors hover:bg-hover hover:text-fg"
        >
          <ThemeIcon className="h-[17px] w-[17px]" />
        </button>
      </div>
    </nav>
  );
}
