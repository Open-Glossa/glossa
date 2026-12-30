// A footnote in the text: a small raised number that the caret steps over and Backspace removes. It
// holds the footnote's words (Markdown, footnoteformat.ts); a click opens them (footnotepanel.ts). The
// number is drawn by the stylesheet, so it follows the order of the footnotes by itself.

import { $applyNodeReplacement, DecoratorNode, type LexicalNode, type SerializedLexicalNode, type NodeKey, type Spread } from "lexical";

type SerializedFootnote = Spread<{ note: string }, SerializedLexicalNode>;

export class FootnoteNode extends DecoratorNode<null> {
  __note: string;

  static getType(): string {
    return "xg-footnote";
  }
  static clone(n: FootnoteNode): FootnoteNode {
    return new FootnoteNode(n.__note, n.__key);
  }
  static importJSON(j: SerializedFootnote): FootnoteNode {
    return $createFootnoteNode(j.note);
  }
  constructor(note = "", key?: NodeKey) {
    super(key);
    this.__note = note;
  }
  exportJSON(): SerializedFootnote {
    return { type: "xg-footnote", version: 1, note: this.getNote() };
  }
  getNote(): string {
    return this.getLatest().__note;
  }
  setNote(note: string): this {
    const w = this.getWritable();
    w.__note = note;
    return w;
  }
  // One invisible character: a line holding only a footnote is not an empty line.
  getTextContent(): string {
    return "\u200b";
  }
  createDOM(): HTMLElement {
    const el = document.createElement("sup");
    el.className = "fn-mark";
    el.contentEditable = "false";
    el.dataset.nodeKey = this.__key;
    el.setAttribute("role", "button");
    el.setAttribute("aria-label", "Footnote");
    el.title = this.__note || "Footnote";
    return el;
  }
  updateDOM(prev: FootnoteNode, dom: HTMLElement): boolean {
    if (prev.__note !== this.__note) dom.title = this.__note || "Footnote";
    return false;
  }
  isInline(): true {
    return true;
  }
  decorate(): null {
    return null;
  }
}

export function $createFootnoteNode(note: string): FootnoteNode {
  return $applyNodeReplacement(new FootnoteNode(note));
}

export function $isFootnoteNode(n: LexicalNode | null | undefined): n is FootnoteNode {
  return n instanceof FootnoteNode;
}
