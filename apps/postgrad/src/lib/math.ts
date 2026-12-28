/**
 * Agents sometimes write LaTeX with `\(…\)` and `\[…\]` delimiters, which the
 * Markdown math parser (like Obsidian) does not recognise. Rewrite them to
 * `$…$` and `$$…$$`, leaving fenced code blocks and inline code untouched.
 */
export function normalizeMath(markdown: string): string {
  if (!markdown.includes("\\(") && !markdown.includes("\\[")) return markdown;
  // Split out code: fenced blocks (``` or ~~~) and inline code spans.
  const code = /(^|\n)(```|~~~)[^\n]*\n[\s\S]*?(?:\n\2[^\n]*(?=\n|$)|$)|`+[^`\n]*`+/g;
  let out = "";
  let last = 0;
  for (const m of markdown.matchAll(code)) {
    out += convert(markdown.slice(last, m.index)) + m[0];
    last = m.index + m[0].length;
  }
  return out + convert(markdown.slice(last));
}

function convert(text: string): string {
  return text
    .replace(/\\\[([\s\S]+?)\\\]/g, (_, body: string) => "$$" + body + "$$")
    .replace(/\\\(([\s\S]+?)\\\)/g, (_, body: string) => "$" + body.trim() + "$");
}
