import { MonitorUp, RotateCw } from "lucide-react";
import { useCallback, useState } from "react";
import { useApp } from "../lib/store";
import { Button, Spinner, cx } from "./ui";

export const GRANT_HINT = "Screen Recording permission is not granted yet, so captures cannot take a screenshot.";
export const RESTART_HINT = "Turn on postgrad under Screen Recording in System Settings, then restart postgrad.";

/**
 * The one-click fix for a missing Screen Recording permission, shared by every place that
 * reports it. Step 1, "Grant access": the backend triggers the macOS prompt and opens the
 * right System Settings pane. macOS applies the grant only after a restart and the app cannot
 * detect it before then, so step 2 asks for the restart.
 */
export function useScreenRecordingFix() {
  const { screenRecordingRequested, grantScreenRecording, restartApp } = useApp();
  const [busy, setBusy] = useState<"grant" | "restart" | null>(null);
  const grant = useCallback(async () => {
    setBusy("grant");
    await grantScreenRecording();
    setBusy(null);
  }, [grantScreenRecording]);
  const restart = useCallback(async () => {
    setBusy("restart");
    await restartApp();
    setBusy(null);
  }, [restartApp]);
  return { step: screenRecordingRequested ? ("restart" as const) : ("grant" as const), busy, grant, restart };
}

/** The buttons alone, for places that bring their own wording (toast, Settings row). */
export function ScreenRecordingActions({ size = "md", className }: { size?: "sm" | "md"; className?: string }) {
  const fix = useScreenRecordingFix();
  return (
    <div className={cx("flex shrink-0 flex-wrap items-center gap-2", className)} data-testid="sr-actions" data-step={fix.step}>
      {fix.step === "grant" ? (
        <Button variant="primary" size={size} onClick={() => void fix.grant()} disabled={fix.busy !== null} icon={fix.busy === "grant" ? <Spinner /> : <MonitorUp className="h-3.5 w-3.5" />} data-testid="sr-grant">
          Grant access
        </Button>
      ) : (
        <>
          <Button variant="primary" size={size} onClick={() => void fix.restart()} disabled={fix.busy !== null} icon={fix.busy === "restart" ? <Spinner /> : <RotateCw className="h-3.5 w-3.5" />} data-testid="sr-restart">
            Restart postgrad
          </Button>
          <Button variant="ghost" size={size} onClick={() => void fix.grant()} disabled={fix.busy !== null} icon={fix.busy === "grant" ? <Spinner /> : undefined} data-testid="sr-reopen">
            Open System Settings
          </Button>
        </>
      )}
    </div>
  );
}

/** A slim persistent banner for the Graph and Inbox screens while the permission is missing. */
export function ScreenRecordingBanner() {
  const { status } = useApp();
  const fix = useScreenRecordingFix();
  if (!status || status.permissions.screenRecording) return null;
  return (
    <div className="flex shrink-0 flex-wrap items-center gap-x-3 gap-y-1.5 border-b border-line bg-warn-soft px-5 py-2" role="alert" data-testid="sr-banner" data-step={fix.step}>
      <MonitorUp className="h-4 w-4 shrink-0 text-warn" aria-hidden="true" />
      <p className="min-w-[14rem] flex-1 text-[12.5px] leading-snug text-fg" data-testid="sr-banner-text">
        {fix.step === "grant" ? GRANT_HINT : RESTART_HINT}
      </p>
      <ScreenRecordingActions size="sm" />
    </div>
  );
}
