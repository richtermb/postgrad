const MIN = 60_000;
const HOUR = 60 * MIN;
const DAY = 24 * HOUR;

export function relativeTime(iso: string | null, now: number = Date.now()): string {
  if (!iso) return "";
  const t = Date.parse(iso);
  if (Number.isNaN(t)) return "";
  const d = now - t;
  const abs = Math.abs(d);
  const fmt = (n: number, unit: string) => (d >= 0 ? `${n}${unit} ago` : `in ${n}${unit}`);
  if (abs < 45_000) return d >= 0 ? "just now" : "in a moment";
  if (abs < HOUR) return fmt(Math.max(1, Math.round(abs / MIN)), "m");
  if (abs < DAY) return fmt(Math.round(abs / HOUR), "h");
  if (abs < 30 * DAY) return fmt(Math.round(abs / DAY), "d");
  return new Date(t).toLocaleDateString(undefined, { year: "numeric", month: "short", day: "numeric" });
}

export function clockTime(iso: string | null): string {
  if (!iso) return "";
  const t = Date.parse(iso);
  if (Number.isNaN(t)) return "";
  return new Date(t).toLocaleString(undefined, { month: "short", day: "numeric", hour: "2-digit", minute: "2-digit" });
}

export function hostOf(url: string | null): string | null {
  if (!url) return null;
  try {
    return new URL(url).host.replace(/^www\./, "");
  } catch {
    return null;
  }
}

export function fileName(path: string | null): string | null {
  if (!path) return null;
  return path.split(/[\\/]/).pop() || null;
}

export function duration(startIso: string, endIso: string | null, now: number = Date.now()): string {
  const ms = Math.max(0, (endIso ? Date.parse(endIso) : now) - Date.parse(startIso));
  if (Number.isNaN(ms)) return "";
  const s = Math.round(ms / 1000);
  if (s < 60) return `${s}s`;
  const m = Math.floor(s / 60);
  return m < 60 ? `${m}m ${s % 60}s` : `${Math.floor(m / 60)}h ${m % 60}m`;
}

export function intervalLabel(days: number): string {
  if (days < 1) return "<1d";
  if (days < 30) return `${Math.round(days)}d`;
  if (days < 365) return `${Math.round(days / 30)}mo`;
  return `${(days / 365).toFixed(1)}y`;
}

/** Short human label for when a card is next due. */
export function dueLabel(card: { state: string; due: string | null }, now: number = Date.now()): string {
  if (card.state === "new" || !card.due) return "new";
  const t = Date.parse(card.due);
  if (Number.isNaN(t)) return "";
  if (t <= now) return "due";
  return relativeTime(card.due, now).replace(/^in /, "due in ");
}

export function plural(n: number, one: string, many: string = one + "s"): string {
  return `${n} ${n === 1 ? one : many}`;
}
