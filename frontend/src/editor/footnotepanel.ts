// The small box where a footnote's words are written, opened beside its number. It holds a plain
// one-paragraph editor, so words can be bold or italic and sources can be cited in them; what is typed
// is kept at once. A footnote left empty is removed.

import { $getNodeByKey, $getRoot, $getSelection, $isRangeSelection, type LexicalEditor } from "lexical";
import { closePopover } from "../popover";
import { button, h } from "../dom";
import { zoteroUsable } from "../connectionstate";
import { $createFootnoteNode, $isFootnoteNode } from "./footnotenode";
import { insertCite } from "./insert";
import type { EditorOptions, RichEditor } from "./types";

type MakeEditor = (host: HTMLElement, opts: EditorOptions) => RichEditor;

export function footnotePanel(editor: LexicalEditor, opts: EditorOptions, make: MakeEditor) {
  let shut: (() => void) | null = null;

  function open(key: string) {
    shut?.();
    const mark = editor.getElementByKey(key);
    const note = editor.getEditorState().read(() => {
      const n = $getNodeByKey(key);
      return $isFootnoteNode(n) ? n.getNote() : null;
    });
    if (!mark || note === null) return;
    const marks = [...(editor.getRootElement()?.querySelectorAll(".fn-mark") ?? [])];
    const title = `Footnote ${marks.indexOf(mark) + 1}`;
    const host = h("div", { class: "fn-text" });
    const panel = h("div", { class: "fn-panel", role: "dialog", "aria-label": title });

    // The text behind stays where it is: changing the footnote must not take the caret back there.
    const change = (to: string | null) => editor.update(() => {
      const n = $getNodeByKey(key);
      if (!$isFootnoteNode(n)) return;
      if (to === null) n.remove();
      else if (n.getNote() !== to) n.setNote(to);
    }, { discrete: true, tag: "skip-dom-selection" });

    const inner: RichEditor = make(host, {
      markdown: note, variant: "compact", label: title, placeholder: "Write the footnote", cites: opts.cites,
      onChange: (md) => change(md), inline: { done: () => close(true) },
    });

    function close(back: boolean) {
      if (shut !== dispose) return;
      const empty = !inner.getMarkdown().trim();
      dispose();
      if (empty) change(null);
      if (back) editor.focus();
    }
    const dispose = () => {
      shut = null;
      document.removeEventListener("pointerdown", outside, true);
      window.removeEventListener("hashchange", leave);
      inner.destroy();
      panel.remove();
    };
    const leave = () => close(false);
    // The source picker and the slash menu belong to the box, wherever they are drawn.
    const outside = (e: PointerEvent) => {
      const t = e.target as Element;
      if (!panel.contains(t) && !t.closest?.(".popover, .sheet-scrim")) close(false);
    };

    const cite = opts.cites ? button("Cite a source", () => {
      opts.cites!.pick(cite!, null, (c) => c && insertCite(inner.lexical, c));
    }) : null;
    const hint = opts.cites && !zoteroUsable()
      ? h("p", { class: "fn-hint" }, "To cite from Zotero, ", h("a", { href: "#settings/plugins" }, "turn on the Zotero plugin"), ".") : null;
    panel.append(h("p", { class: "pop-title" }, title), host, hint ?? "",
      h("div", { class: "fn-actions" }, cite ?? "",
        button("Remove", () => { closePopover(); dispose(); change(null); editor.focus(); }, { class: "link small danger-link" }),
        button("Done", () => close(true), { class: "primary" })));
    panel.addEventListener("keydown", (e) => {
      if (e.key === "Escape") {
        e.preventDefault();
        e.stopPropagation();
        close(true);
      }
    });
    document.body.append(panel);
    const r = mark.getBoundingClientRect();
    const below = r.bottom + 6;
    const top = below + panel.offsetHeight > window.innerHeight - 8 ? r.top - panel.offsetHeight - 6 : below;
    panel.style.top = `${Math.max(8, top)}px`;
    panel.style.left = `${Math.max(8, Math.min(r.left - 24, window.innerWidth - panel.offsetWidth - 8))}px`;
    document.addEventListener("pointerdown", outside, true);
    window.addEventListener("hashchange", leave);
    shut = dispose;
    inner.focus();
  }

  return {
    open,
    // insert puts a new footnote after the caret (after any selected words) and opens it.
    insert: () => void setTimeout(() => {
      // Later, because a shortcut arrives inside an edit, where this one would only be queued.
      let key = "";
      editor.update(() => {
        let s = $getSelection();
        if (!$isRangeSelection(s)) {
          $getRoot().selectEnd();
          s = $getSelection();
        }
        if (!$isRangeSelection(s)) return;
        if (!s.isCollapsed()) {
          const end = s.isBackward() ? s.anchor : s.focus;
          s.anchor.set(end.key, end.offset, end.type);
          s.focus.set(end.key, end.offset, end.type);
        }
        const n = $createFootnoteNode("");
        s.insertNodes([n]);
        n.selectNext(0, 0);
        key = n.getKey();
      }, { discrete: true });
      if (key) open(key);
    }, 0),
    destroy: () => shut?.(),
  };
}
