import { describe, expect, it } from "vitest";
import {
  linkKey,
  noteBody,
  parseWikilinkHref,
  remarkWikilinks,
  resolveWikilink,
  stripFrontmatter,
  stripLeadingTitle,
  tokenizeWikilinks,
  wikilinkHref,
} from "./wikilinks";

const links = [
  { id: "concepts/entropy", title: "Entropy" },
  { id: "concepts/maxwells-demon", title: "Maxwell's demon" },
  { id: "concepts/kullback-leibler-divergence", title: "Kullback–Leibler divergence" },
  { id: "sources/entropy-wikipedia", title: "Entropy — Wikipedia" },
];

describe("tokenizeWikilinks", () => {
  it("splits text and links, keeping order", () => {
    expect(tokenizeWikilinks("See [[Entropy]] and [[Maxwell's demon|the demon]].")).toEqual([
      { type: "text", value: "See " },
      { type: "wikilink", target: "Entropy", heading: null, label: "Entropy" },
      { type: "text", value: " and " },
      { type: "wikilink", target: "Maxwell's demon", heading: null, label: "the demon" },
      { type: "text", value: "." },
    ]);
  });

  it("handles headings, paths and embeds", () => {
    const [a, , b, , c] = tokenizeWikilinks("[[Entropy#History]] [[concepts/entropy]] ![[Entropy]]");
    expect(a).toEqual({ type: "wikilink", target: "Entropy", heading: "History", label: "Entropy › History" });
    expect(b).toMatchObject({ target: "concepts/entropy", label: "entropy" });
    expect(c).toMatchObject({ type: "wikilink", target: "Entropy" });
  });

  it("leaves malformed brackets as text", () => {
    expect(tokenizeWikilinks("a [[ ]] b [[open")).toEqual([{ type: "text", value: "a [[ ]] b [[open" }]);
    expect(tokenizeWikilinks("no links")).toEqual([{ type: "text", value: "no links" }]);
    expect(tokenizeWikilinks("")).toEqual([]);
  });
});

describe("resolveWikilink", () => {
  it("resolves by title, id, basename and slug, case-insensitively", () => {
    expect(resolveWikilink("Entropy", links)?.id).toBe("concepts/entropy");
    expect(resolveWikilink("entropy", links)?.id).toBe("concepts/entropy");
    expect(resolveWikilink("concepts/entropy", links)?.id).toBe("concepts/entropy");
    expect(resolveWikilink("concepts/entropy.md", links)?.id).toBe("concepts/entropy");
    expect(resolveWikilink("maxwells-demon", links)?.id).toBe("concepts/maxwells-demon");
    expect(resolveWikilink("Maxwell’s Demon", links)?.id).toBe("concepts/maxwells-demon");
    expect(resolveWikilink("Kullback-Leibler divergence", links)?.id).toBe("concepts/kullback-leibler-divergence");
  });

  it("prefers the exact title over a lookalike source note", () => {
    expect(resolveWikilink("Entropy — Wikipedia", links)?.id).toBe("sources/entropy-wikipedia");
    expect(resolveWikilink("Entropy", links)?.id).toBe("concepts/entropy");
  });

  it("returns null for targets that are not in the vault", () => {
    expect(resolveWikilink("Ergodic hypothesis", links)).toBeNull();
    expect(resolveWikilink("", links)).toBeNull();
    expect(resolveWikilink("???", links)).toBeNull();
    expect(resolveWikilink("Entropy", [])).toBeNull();
  });
});

describe("href round trip", () => {
  it("encodes and decodes arbitrary targets", () => {
    for (const t of ["Entropy", "Maxwell's demon", "a/b c#d", "100% “quoted”"]) {
      expect(parseWikilinkHref(wikilinkHref(t))).toBe(t);
    }
    expect(parseWikilinkHref("https://example.com")).toBeNull();
    expect(parseWikilinkHref(undefined)).toBeNull();
    expect(parseWikilinkHref("#/wikilink/%E0%A4%A")).toBeNull();
  });
});

describe("remarkWikilinks", () => {
  const run = (tree: unknown) => {
    remarkWikilinks()(tree);
    return tree;
  };

  it("rewrites text nodes into link nodes", () => {
    const tree = { type: "root", children: [{ type: "paragraph", children: [{ type: "text", value: "x [[Entropy|S]] y" }] }] };
    expect(run(tree)).toEqual({
      type: "root",
      children: [
        {
          type: "paragraph",
          children: [
            { type: "text", value: "x " },
            { type: "link", url: wikilinkHref("Entropy"), children: [{ type: "text", value: "S" }] },
            { type: "text", value: " y" },
          ],
        },
      ],
    });
  });

  it("does not touch code or existing links", () => {
    const tree = {
      type: "root",
      children: [
        { type: "code", value: "[[Entropy]]" },
        { type: "paragraph", children: [{ type: "inlineCode", value: "[[Entropy]]" }, { type: "link", url: "https://x", children: [{ type: "text", value: "[[Entropy]]" }] }] },
      ],
    };
    const before = JSON.stringify(tree);
    expect(JSON.stringify(run(tree))).toBe(before);
  });
});

describe("note body helpers", () => {
  it("strips frontmatter only at the very top", () => {
    expect(stripFrontmatter("---\ntitle: A\ntags: [x]\n---\n# A\nbody")).toBe("# A\nbody");
    expect(stripFrontmatter("text\n---\nnot: fm\n---\n")).toBe("text\n---\nnot: fm\n---\n");
    expect(stripFrontmatter("---\nunterminated")).toBe("---\nunterminated");
  });

  it("drops a leading H1 only when it repeats the title", () => {
    expect(stripLeadingTitle("# Entropy\n\nBody", "Entropy")).toBe("\nBody");
    expect(stripLeadingTitle("# Something else\n\nBody", "Entropy")).toBe("# Something else\n\nBody");
    expect(stripLeadingTitle("## Entropy\n", "Entropy")).toBe("## Entropy\n");
    expect(noteBody("---\na: 1\n---\n\n# Maxwell's Demon\n\nBody", "Maxwell’s demon")).toBe("Body");
  });

  it("normalises keys", () => {
    expect(linkKey("  Kullback–Leibler Divergence.md ")).toBe("kullback-leibler-divergence");
    expect(linkKey("concepts/ATP")).toBe("concepts/atp");
  });
});
