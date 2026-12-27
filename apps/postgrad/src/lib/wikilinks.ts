import type { NoteRef } from "./types";

/**
 * Obsidian-style [[wikilinks]].
 *
 * Supported forms: [[Target]], [[Target|label]], [[Target#Heading]], [[folder/target]],
 * and embeds (![[Target]]), which are rendered as plain links.
 */

export const WIKILINK_HREF_PREFIX = "#/wikilink/";

export type WikilinkToken =
  | { type: "text"; value: string }
  | { type: "wikilink"; target: string; heading: string | null; label: string };

const WIKILINK_RE = /!?\[\[([^\[\]\n]+?)\]\]/g;

export function tokenizeWikilinks(text: string): WikilinkToken[] {
  const out: WikilinkToken[] = [];
  let last = 0;
  for (const m of text.matchAll(WIKILINK_RE)) {
    const inner = m[1] ?? "";
    const pipe = inner.indexOf("|");
    const rawTarget = (pipe === -1 ? inner : inner.slice(0, pipe)).trim();
    const alias = pipe === -1 ? "" : inner.slice(pipe + 1).trim();
    const hash = rawTarget.indexOf("#");
    const target = (hash === -1 ? rawTarget : rawTarget.slice(0, hash)).trim();
    const heading = hash === -1 ? null : rawTarget.slice(hash + 1).trim() || null;
    if (!target && !heading) continue; // "[[ ]]" is just text
    const start = m.index ?? 0;
    if (start > last) out.push({ type: "text", value: text.slice(last, start) });
    out.push({ type: "wikilink", target, heading, label: alias || defaultLabel(target, heading) });
    last = start + m[0].length;
  }
  if (last < text.length) out.push({ type: "text", value: text.slice(last) });
  return out;
}

function defaultLabel(target: string, heading: string | null): string {
  const base = target.split("/").pop() ?? target;
  if (!base) return heading ?? "";
  return heading ? `${base} › ${heading}` : base;
}

/** Normalised key used to compare link targets: case-, punctuation- and extension-insensitive. */
export function linkKey(s: string): string {
  return s
    .trim()
    .replace(/\.md$/i, "")
    .normalize("NFKD")
    .replace(/[\u0300-\u036f]/g, "")
    .toLowerCase()
    .replace(/['’]/g, "")
    .replace(/[^a-z0-9/]+/g, "-")
    .replace(/^-+|-+$/g, "")
    .replace(/-*\/-*/g, "/");
}

function baseName(key: string): string {
  return key.split("/").pop() ?? key;
}

/**
 * Resolve a wikilink target against a note's outgoing `links` (as supplied by the backend).
 * Tries, in order: exact id, id path, title, then file basename. Returns null when the
 * target is not in the vault (rendered muted).
 */
export function resolveWikilink(target: string, links: readonly NoteRef[]): NoteRef | null {
  const raw = target.trim().replace(/\.md$/i, "");
  if (!raw) return null;
  const exact = links.find((l) => l.id === raw || l.id.replace(/\.md$/i, "") === raw);
  if (exact) return exact;
  const key = linkKey(raw);
  if (!key) return null;
  return (
    links.find((l) => linkKey(l.id) === key) ??
    links.find((l) => linkKey(l.title) === key) ??
    links.find((l) => baseName(linkKey(l.id)) === baseName(key)) ??
    null
  );
}

export function wikilinkHref(target: string): string {
  return WIKILINK_HREF_PREFIX + encodeURIComponent(target);
}

export function parseWikilinkHref(href: string | undefined): string | null {
  if (!href || !href.startsWith(WIKILINK_HREF_PREFIX)) return null;
  try {
    return decodeURIComponent(href.slice(WIKILINK_HREF_PREFIX.length));
  } catch {
    return null;
  }
}

// --- remark plugin -------------------------------------------------------------------------

type MdNode = { type: string; value?: string; url?: string; children?: MdNode[] };

/**
 * remark plugin: rewrites [[wikilinks]] inside text nodes into link nodes whose URL carries the
 * raw target. Code spans/blocks and existing links are left alone because their content is
 * not a `text` child we descend into.
 */
export function remarkWikilinks() {
  return (tree: unknown) => {
    transform(tree as MdNode);
  };
}

function transform(node: MdNode): void {
  if (!node.children || node.type === "link" || node.type === "linkReference") return;
  const next: MdNode[] = [];
  for (const child of node.children) {
    if (child.type === "text" && typeof child.value === "string" && child.value.includes("[[")) {
      for (const tok of tokenizeWikilinks(child.value)) {
        if (tok.type === "text") next.push({ type: "text", value: tok.value });
        else
          next.push({
            type: "link",
            url: wikilinkHref(tok.target),
            children: [{ type: "text", value: tok.label }],
          });
      }
    } else {
      transform(child);
      next.push(child);
    }
  }
  node.children = next;
}

// --- note body helpers ---------------------------------------------------------------------

/** Remove a leading YAML frontmatter block, if the backend left it in `markdown`. */
export function stripFrontmatter(markdown: string): string {
  const m = /^\uFEFF?---[ \t]*\r?\n[\s\S]*?\r?\n(?:---|\.\.\.)[ \t]*(?:\r?\n|$)/.exec(markdown);
  return m ? markdown.slice(m[0].length) : markdown;
}

/** Drop a leading "# Title" heading that merely repeats the note title shown in the panel header. */
export function stripLeadingTitle(markdown: string, title: string): string {
  const m = /^\s*#[ \t]+(.+?)[ \t]*#*[ \t]*(?:\r?\n|$)/.exec(markdown);
  if (m && linkKey(m[1] ?? "") === linkKey(title)) return markdown.slice(m[0].length);
  return markdown;
}

export function noteBody(markdown: string, title: string): string {
  return stripLeadingTitle(stripFrontmatter(markdown), title).replace(/^\s+/, "");
}
