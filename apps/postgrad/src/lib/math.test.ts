import { describe, expect, it } from "vitest";
import { normalizeMath } from "./math";

describe("normalizeMath", () => {
  it("leaves dollar-delimited math and plain text alone", () => {
    const md = "Entropy is $S = k_B \\ln W$.\n\n$$H = -\\sum p \\log p$$";
    expect(normalizeMath(md)).toBe(md);
  });

  it("rewrites \\( \\) and \\[ \\] delimiters", () => {
    expect(normalizeMath("So \\( a^2 + b^2 = c^2 \\) holds.")).toBe("So $a^2 + b^2 = c^2$ holds.");
    expect(normalizeMath("\\[\nE = mc^2\n\\]")).toBe("$$\nE = mc^2\n$$");
  });

  it("does not touch code", () => {
    const md = "Use `\\(x\\)` inline.\n\n```tex\n\\[ y \\]\n```\n\nBut \\(z\\) converts.";
    expect(normalizeMath(md)).toBe("Use `\\(x\\)` inline.\n\n```tex\n\\[ y \\]\n```\n\nBut $z$ converts.");
  });
});
