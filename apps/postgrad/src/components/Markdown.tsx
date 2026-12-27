import { memo, useMemo } from "react";
import ReactMarkdown, { type Components } from "react-markdown";
import remarkGfm from "remark-gfm";
import type { NoteRef } from "../lib/types";
import { parseWikilinkHref, remarkWikilinks, resolveWikilink } from "../lib/wikilinks";

type Props = {
  markdown: string;
  /** The note's outgoing links, used to resolve [[wikilinks]] to note ids. */
  links: readonly NoteRef[];
  onOpenNote: (id: string) => void;
};

const remarkPlugins = [remarkGfm, remarkWikilinks];

/** Note body: GFM Markdown with [[wikilinks]] turned into in-app links. */
export const Markdown = memo(function Markdown({ markdown, links, onOpenNote }: Props) {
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
    <div className="prose-note">
      <ReactMarkdown remarkPlugins={remarkPlugins} components={components}>
        {markdown}
      </ReactMarkdown>
    </div>
  );
});
