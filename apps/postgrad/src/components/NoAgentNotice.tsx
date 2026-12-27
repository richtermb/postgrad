import { AlertTriangle } from "lucide-react";

/** Explains that neither agent CLI is installed, and how to install one. */
export function NoAgentNotice({ purpose, testid = "no-agent" }: { purpose: string; testid?: string }) {
  return (
    <div className="flex shrink-0 items-start gap-3 border-b border-line bg-warn-soft px-5 py-3" data-testid={testid} role="alert">
      <AlertTriangle className="mt-0.5 h-4 w-4 shrink-0 text-warn" aria-hidden="true" />
      <div className="min-w-0 text-[13px] leading-relaxed">
        <p className="font-medium text-fg">No agent CLI found</p>
        <p className="text-muted">{purpose} Install either one, sign in once in a terminal, then reopen postgrad:</p>
        <ul className="mt-1.5 flex flex-col gap-1 text-muted">
          <li className="flex flex-wrap items-center gap-x-2">
            <span className="w-[5.5rem] shrink-0 text-fg">Claude Code</span>
            <code className="rounded border border-line bg-surface px-1.5 py-px font-mono text-[12px] text-fg select-all">npm install -g @anthropic-ai/claude-code</code>
          </li>
          <li className="flex flex-wrap items-center gap-x-2">
            <span className="w-[5.5rem] shrink-0 text-fg">Codex</span>
            <code className="rounded border border-line bg-surface px-1.5 py-px font-mono text-[12px] text-fg select-all">npm install -g @openai/codex</code>
          </li>
        </ul>
      </div>
    </div>
  );
}
