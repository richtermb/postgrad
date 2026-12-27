import { Check } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { api } from "../lib/api";

/**
 * Live feedback for the mouse-shake gesture: a ring that fills while the user is shaking and
 * confirms when the capture fires. Hidden when idle.
 */
export function ShakeIndicator() {
  const [progress, setProgress] = useState(0);
  const [fired, setFired] = useState(false);
  const firedTimer = useRef<number | null>(null);

  useEffect(() => {
    const offProgress = api.on("shake:progress", ({ progress: p }) => setProgress(Math.max(0, Math.min(1, Number.isFinite(p) ? p : 0))));
    const offFired = api.on("shake:triggered", () => {
      setFired(true);
      if (firedTimer.current) window.clearTimeout(firedTimer.current);
      firedTimer.current = window.setTimeout(() => {
        setFired(false);
        setProgress(0);
      }, 1400);
    });
    return () => {
      offProgress();
      offFired();
      if (firedTimer.current) window.clearTimeout(firedTimer.current);
    };
  }, []);

  const visible = fired || progress > 0.02;
  const r = 9;
  const c = 2 * Math.PI * r;
  const shown = fired ? 1 : progress;

  return (
    <div
      aria-live="polite"
      data-testid="shake-indicator"
      data-visible={visible}
      className={`pointer-events-none fixed top-4 left-1/2 z-50 -translate-x-1/2 transition-all duration-150 ${visible ? "translate-y-0 opacity-100" : "-translate-y-2 opacity-0"}`}
    >
      <div className="flex items-center gap-2.5 rounded-full border border-line-strong bg-surface py-1.5 pr-3.5 pl-2 shadow-pop">
        <span className="relative inline-flex h-6 w-6 items-center justify-center">
          <svg viewBox="0 0 24 24" className="h-6 w-6 -rotate-90">
            <circle cx="12" cy="12" r={r} fill="none" stroke="var(--border-strong)" strokeWidth="2.5" />
            <circle
              cx="12"
              cy="12"
              r={r}
              fill="none"
              stroke={fired ? "var(--ok)" : "var(--accent)"}
              strokeWidth="2.5"
              strokeLinecap="round"
              strokeDasharray={c}
              strokeDashoffset={c * (1 - shown)}
              style={{ transition: "stroke-dashoffset 90ms linear" }}
            />
          </svg>
          {fired && <Check className="absolute h-3 w-3 text-ok" strokeWidth={3} />}
        </span>
        <span className="text-[12.5px] font-medium whitespace-nowrap text-fg">{fired ? "Captured" : "Keep shaking to capture"}</span>
      </div>
    </div>
  );
}
