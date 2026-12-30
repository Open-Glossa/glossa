import { describe, expect, it } from "vitest";
import { footnoteMarkdown, inlineFootnotes, parseFootnote } from "./footnoteformat";
import { parseMarkdown, toMarkdown } from "./markdown";

describe("footnotes", () => {
  it("round-trips a footnote holding a citation, marks and brackets with no partner", () => {
    const md = "Grace^[See [@zotero:ABCD2345, p. 3], *passim*.] is plain.";
    expect(toMarkdown(parseMarkdown(md))).toBe(md);
    for (const words of ["a ] alone", "[sic and [x](#y)", "see [@lib:01A, p. 2]"]) {
      expect(parseFootnote(footnoteMarkdown(words))?.note).toBe(words);
    }
  });
  it("reads pasted footnotes written apart from their marks", () => {
    expect(inlineFootnotes("One[^1] two[^x].\n\n[^1]: First\n  and more\n")).toBe("One^[First and more] two[^x].\n\n");
  });
});
