import { Award, TrendingDown, TrendingUp } from "lucide-react";
import { useEffect, useRef } from "react";
import { clampLevel, LEVELS, levelLabel, MAX_LEVEL, type LevelChange } from "../lib/tutor";
import type { TutorSession } from "../lib/types";
import { SectionLabel, cx } from "./ui";

type Props = {
  session: TutorSession;
  /** Latest level change per subskill name; a change newer than this view animates. */
  changes: Record<string, LevelChange> | undefined;
  /** The store's change counter, used to tell fresh changes from ones made before this view opened. */
  seq: number;
  onOpenNote: (id: string) => void;
};

/** The tutor's picture of the learner: one 0–5 bar per subskill, drawn by the app from session data. */
export function SkillMap({ session, changes, seq, onOpenNote }: Props) {
  const target = clampLevel(session.targetLevel);
  const pct = Math.round(Math.min(1, Math.max(0, session.overall)) * 100);
  const atTarget = session.skills.filter((k) => k.level >= target).length;
  // Only changes that happen while this session is on screen get the highlight.
  const base = useRef({ id: session.id, seq });
  if (base.current.id !== session.id) base.current = { id: session.id, seq };

  return (
    <div className="flex min-h-0 flex-1 flex-col" data-testid="skill-map" data-completed={session.completed}>
      <div className="shrink-0 border-b border-line px-4 pt-3 pb-3.5">
        <SectionLabel>Skill map</SectionLabel>
        {session.completed ? (
          <div className="mt-2.5 flex items-center gap-2.5 rounded-lg bg-ok-soft px-3 py-2.5 text-ok" data-testid="skill-map-mastered">
            <Award className="h-5 w-5 shrink-0" strokeWidth={1.75} aria-hidden="true" />
            <div className="min-w-0">
              <p className="text-[13.5px] font-semibold">Mastered</p>
              <p className="text-[12px] opacity-85">
                All {session.skills.length} subskills at level {target} or above
              </p>
            </div>
          </div>
        ) : (
          <div className="mt-2 flex items-baseline gap-2">
            <span className="text-[26px] leading-none font-semibold tracking-[-0.02em] tabular-nums" data-testid="skill-map-overall">
              {pct}%
            </span>
            <span className="text-[12px] text-muted">
              {session.skills.length === 0 ? "the tutor is choosing the subskills" : `${atTarget} of ${session.skills.length} subskills at target`}
            </span>
          </div>
        )}
        <div className="mt-2.5 h-1 overflow-hidden rounded-full bg-raised" role="progressbar" aria-label="Overall progress" aria-valuemin={0} aria-valuemax={100} aria-valuenow={pct}>
          <div className={cx("h-full rounded-full transition-[width] duration-500", session.completed ? "bg-ok" : "bg-accent")} style={{ width: `${pct}%` }} />
        </div>
        <p className="mt-2 flex items-center gap-1.5 text-[11.5px] text-faint" data-testid="skill-map-target">
          <span className="h-2.5 w-[2px] rounded-full bg-muted" aria-hidden="true" />
          Target: level {target}, {levelLabel(target).toLowerCase()}
        </p>
      </div>

      <div className="min-h-0 flex-1 overflow-y-auto">
        {session.skills.length === 0 ? (
          <p className="px-4 py-4 leading-relaxed text-muted">The subskills appear here once the tutor has broken the topic down.</p>
        ) : (
          <ul className="py-1.5">
            {session.skills.map((k) => {
              const change = changes?.[k.name];
              const fresh = (change?.seq ?? 0) > base.current.seq;
              // Re-keying on a fresh change restarts the highlight animation.
              return <SkillRow key={`${k.name}\u0000${fresh ? change?.seq : ""}`} skill={k} target={target} change={change} fresh={fresh} onOpenNote={onOpenNote} />;
            })}
          </ul>
        )}
        <div className="border-t border-line px-4 py-3">
          <SectionLabel>Levels</SectionLabel>
          <ol className="mt-1.5 flex flex-col gap-0.5 text-[11.5px] text-faint">
            {LEVELS.map((label, i) => (
              <li key={label} className={cx("flex gap-1.5", i === target && "text-muted")}>
                <span className="w-2 shrink-0 tabular-nums">{i}</span>
                <span className="truncate">
                  {label}
                  {i === target && " (target)"}
                </span>
              </li>
            ))}
          </ol>
        </div>
      </div>
    </div>
  );
}

function SkillRow({
  skill,
  target,
  change,
  fresh,
  onOpenNote,
}: {
  skill: TutorSession["skills"][number];
  target: number;
  change: LevelChange | undefined;
  fresh: boolean;
  onOpenNote: (id: string) => void;
}) {
  const level = clampLevel(skill.level);
  const reached = level >= target;
  const dir = change && fresh ? (change.to > change.from ? "up" : "down") : null;
  const row = useRef<HTMLLIElement>(null);

  // Bring a subskill whose level just moved into view.
  useEffect(() => {
    if (dir) row.current?.scrollIntoView({ block: "nearest" });
  }, [dir, change?.seq]);

  return (
    <li
      ref={row}
      className={cx("relative px-4 py-2", dir === "up" && "animate-level-up", dir === "down" && "animate-level-down")}
      data-skill={skill.name}
      data-level={level}
      data-focus={skill.focus}
      data-change={dir ?? undefined}
    >
      {skill.focus && <span className="absolute inset-y-1.5 left-0 w-[3px] rounded-r bg-accent" aria-hidden="true" />}
      <div className="flex items-center gap-2">
        {skill.note ? (
          <button type="button" onClick={() => skill.note && onOpenNote(skill.note)} title={`Open the note “${skill.name}”`} className="min-w-0 truncate text-left text-[13px] font-medium text-fg underline decoration-line-strong underline-offset-[3px] hover:decoration-accent">
            {skill.name}
          </button>
        ) : (
          <span className="min-w-0 truncate text-[13px] font-medium text-fg" title={skill.name}>
            {skill.name}
          </span>
        )}
        {skill.focus && <span className="shrink-0 rounded-full bg-accent-soft px-1.5 text-[10.5px] leading-[1.5] font-semibold text-accent">now</span>}
        {dir && change && (
          <span className={cx("animate-fade-late ml-auto inline-flex shrink-0 items-center gap-1 text-[11.5px] font-semibold tabular-nums", dir === "up" ? "text-ok" : "text-danger")} data-testid="level-change">
            {dir === "up" ? <TrendingUp className="h-3 w-3" /> : <TrendingDown className="h-3 w-3" />}
            {change.from} → {change.to}
          </span>
        )}
      </div>
      <div className="mt-1.5 flex items-center gap-2.5">
        <div className="relative flex h-1.5 min-w-0 flex-1 gap-[3px]" role="meter" aria-label={`${skill.name}: level ${level} of ${MAX_LEVEL}, ${levelLabel(level)}`} aria-valuemin={0} aria-valuemax={MAX_LEVEL} aria-valuenow={level}>
          {Array.from({ length: MAX_LEVEL }, (_, i) => (
            <span key={i} className={cx("h-full flex-1 rounded-[2px] transition-colors duration-300", i < level ? (reached ? "bg-ok" : "bg-accent") : "bg-raised")} />
          ))}
          {/* Target marker: a tick at the end of the target-level segment. */}
          <span
            className={cx("absolute -top-1 -bottom-1 w-[2px] -translate-x-1/2 rounded-full", reached ? "bg-ok" : "bg-muted")}
            style={{ left: `calc(${(target / MAX_LEVEL) * 100}% - ${target === MAX_LEVEL ? 1 : 1.5}px)` }}
            title={`Target: level ${target}`}
            data-testid="target-marker"
          />
        </div>
        <span className={cx("w-[9.5rem] shrink-0 truncate text-[11.5px] tabular-nums", reached ? "text-ok" : "text-muted")} data-testid="level-label">
          <span className="font-semibold">{level}</span> · {levelLabel(level)}
        </span>
      </div>
    </li>
  );
}
