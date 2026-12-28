import { memo, useMemo } from "react";
import ReactMarkdown, { type Components } from "react-markdown";
import remarkGfm from "remark-gfm";
import remarkMath from "remark-math";
import rehypeKatex from "rehype-katex";
import "katex/dist/katex.min.css";
import { normalizeMath } from "../lib/math";
import type { NoteRef } from "../lib/types";
import { parseWikilinkHref, remarkWikilinks, resolveWikilink } from "../lib/wikilinks";

type Props = {
  markdown: string;
  /** The note's outgoing links, used to resolve [[wikilinks]] to note ids. */
  links: readonly NoteRef[];
  onOpenNote: (id: string) => void;
  /** Compact rendering for short texts such as flashcards: no note typography. */
  compact?: boolean;
};

const remarkPlugins = [remarkGfm, remarkMath, remarkWikilinks];
// A formula the agent got wrong is shown as written instead of breaking the note.
const rehypePlugins = [[rehypeKatex, { throwOnError: false, strict: false }]] as never;

/** Note body: GFM Markdown with [[wikilinks]] turned into in-app links. */
export const Markdown = memo(function Markdown({ markdown, links, onOpenNote, compact }: Props) {
  const source = useMemo(() => normalizeMath(markdown), [markdown]);
  const components = useMemo<Components>(
    () => ({
      a({ href, children }) {
        const target = parseWikilinkHref(href);
        if (target === null) {
          return (
            <a href={href} target="_blank" rel="noreferrer noopener">
              {children}
            </a>
          );
        }
        const hit = resolveWikilink(target, links);
        if (!hit) {
          return (
            <span className="wikilink-missing" title={`“${target}” is not in your vault yet`} data-wikilink="missing">
              {children}
            </span>
          );
        }
        return (
          <a
            href={`#/graph?note=${encodeURIComponent(hit.id)}`}
            className="wikilink"
            data-wikilink={hit.id}
            title={hit.title}
            onClick={(e) => {
              e.preventDefault();
              onOpenNote(hit.id);
            }}
          >
            {children}
          </a>
        );
      },
      table({ children }) {
        return (
          <div className="table-wrap">
            <table>{children}</table>
          </div>
        );
      },
    }),
    [links, onOpenNote],
  );

  return (
    <div className={compact ? "prose-compact" : "prose-note"}>
      <ReactMarkdown remarkPlugins={remarkPlugins} rehypePlugins={rehypePlugins} components={components}>
        {source}
      </ReactMarkdown>
    </div>
  );
});
