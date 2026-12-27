import { AlertCircle, CheckCircle2, Info, X } from "lucide-react";
import { useApp } from "../lib/store";
import { RESTART_HINT, ScreenRecordingActions } from "./ScreenRecordingFix";

export function Toasts() {
  const { toasts, dismissToast, screenRecordingRequested } = useApp();
  return (
    <div className="pointer-events-none fixed right-4 bottom-4 z-50 flex w-[min(360px,calc(100vw-2rem))] flex-col gap-2" role="status" aria-live="polite">
      {toasts.map((t) => {
        const Icon = t.tone === "ok" ? CheckCircle2 : t.tone === "error" ? AlertCircle : Info;
        return (
          <div key={t.id} data-testid="toast" data-tone={t.tone} data-fix={t.fix} className="animate-toast pointer-events-auto flex items-start gap-2.5 rounded-lg border border-line-strong bg-surface p-3 shadow-pop">
            <Icon className={`mt-px h-4 w-4 shrink-0 ${t.tone === "ok" ? "text-ok" : t.tone === "error" ? "text-danger" : "text-muted"}`} aria-hidden="true" />
            <div className="min-w-0 flex-1">
              <p className="font-medium text-fg">{t.title}</p>
              {t.fix === "grantScreenRecording" && screenRecordingRequested ? (
                <p className="mt-0.5 break-words text-[12px] text-muted">{RESTART_HINT}</p>
              ) : (
                t.body && <p className="mt-0.5 line-clamp-3 break-words text-[12px] text-muted">{t.body}</p>
              )}
              {t.fix === "grantScreenRecording" && <ScreenRecordingActions size="sm" className="mt-2" />}
              {t.action && (
                <button
                  type="button"
                  className="mt-1.5 text-[12px] font-medium text-accent hover:underline"
                  onClick={() => {
                    t.action?.run();
                    dismissToast(t.id);
                  }}
                >
                  {t.action.label}
                </button>
              )}
            </div>
            <button type="button" aria-label="Dismiss" onClick={() => dismissToast(t.id)} className="rounded p-0.5 text-faint hover:bg-hover hover:text-fg">
              <X className="h-3.5 w-3.5" />
            </button>
          </div>
        );
      })}
    </div>
  );
}
