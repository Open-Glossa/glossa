// Documents' home page on a phone: what you have made, by kind, with one New button and a search over what you have
// written. On a computer the column beside every Documents view (views/work.ts) does this.

import { Message, Note, run } from "../api";
import { button, clear, h } from "../dom";
import { icon } from "../icons";
import { DOCUMENT_EXTRAS, DOCUMENT_KINDS, kindCounts } from "../documentkinds";
import { newSermon, openNewMenu } from "../documentsnew";
import { openInStudy } from "../document/open";
import { navigate } from "../state";
import { passageText, untitled } from "../sermonwords";
import { noteName } from "../notes";
import { emptyState, onWorkChanged, workChanged } from "../work";
import type { SermonDoc } from "./sermons";
import { emptyInk, serializeInk } from "../editor/ink";

export function documentsView() {
  const msg = new Message();
  const newBtn = h("button", { type: "button", class: "primary new-btn", "aria-haspopup": "menu", "aria-expanded": "false" }, icon("plus"), h("span", {}, "New"));
  const query = h("input", { type: "search", placeholder: "Search what you have written", "aria-label": "Search what you have written", class: "work-search" });
  const kinds = h("ul", { class: "docs-kinds" });
  const extras = h("p", { class: "docs-extras" }, h("span", {}, "More:"),
    DOCUMENT_EXTRAS.map((k) => button(k.label, () => navigate(k.view), { class: "link" })));
  const home = h("div", {}, kinds, extras);
  const found = h("ul", { class: "work-cards", "aria-label": "Found", hidden: true });
  const el = h("div", { class: "view work-view docs-home" },
    h("div", { class: "work-head" }, h("div", { class: "work-heading" }, h("h1", { class: "work-h1" }, "Documents")), newBtn),
    h("div", { class: "work-tools" }, query), msg.el, home, found);
  let seq = 0;
  let timer = 0;

  async function refresh() {
    const counts = await kindCounts(msg);
    clear(kinds, DOCUMENT_KINDS.map((k) => {
      const b = h("button", { type: "button", class: "docs-kind", onclick: () => navigate(k.view) },
        icon(k.icon), h("span", { class: "docs-kind-name" }, k.label), h("span", { class: "count" }, counts[k.view] ?? ""), icon("next"));
      return h("li", {}, b);
    }));
  }

  async function search() {
    const n = ++seq;
    const q = query.value.trim();
    home.hidden = !!q;
    found.hidden = !q;
    if (!q) return;
    const [notes, sermons] = await Promise.all([
      msg.attempt(() => run<Note[]>("note.search", { query: q, limit: 30 })),
      msg.attempt(() => run<SermonDoc[]>("document.list", { query: q })),
    ]);
    if (n !== seq) return;
    const card = (title: string, sub: string, go: () => void) =>
      h("li", {}, h("button", { type: "button", class: "work-card docs-hit", onclick: go }, h("strong", {}, title), h("span", { class: "hint" }, sub)));
    const hits = [
      ...(notes ?? []).map((x) => card(noteName(x), ["Note", x.ref?.display ?? x.item_title].filter(Boolean).join(" · "), () => navigate(`notes/note/${x.id}`))),
      ...(sermons ?? []).slice(0, 30).map((d) => card(d.title || untitled(d.kind), ["Sermon", passageText(d)].filter(Boolean).join(" · "), () => navigate(`sermons/${d.id}`))),
    ];
    clear(found, hits.length ? hits : h("li", { class: "work-empty" }, emptyState("search", "Nothing matches", "Try other words.")));
  }

  async function handwritten() {
    const n = await msg.attempt(() => run<Note>("note.create", { title: "", body: serializeInk(emptyInk()) }));
    if (!n) return;
    workChanged();
    openInStudy({ kind: "note", target: n.id, title: noteName(n) });
  }

  async function note(body?: string) {
    if (!body) return navigate("notes/new");
    const n = await msg.attempt(() => run<Note>("note.create", { title: "", body }));
    if (!n) return;
    workChanged();
    navigate(`notes/note/${n.id}`);
  }

  newBtn.addEventListener("click", () => openNewMenu(newBtn, msg,
    { note: (b) => void note(b), sermon: (b) => void newSermon(msg, b), handwritten: () => void handwritten() }));
  query.addEventListener("input", () => {
    clearTimeout(timer);
    timer = window.setTimeout(() => void search(), 220);
  });
  onWorkChanged(() => { if (el.offsetParent !== null) void refresh(); });

  return { el, show: async () => { await Promise.all([refresh(), search()]); } };
}
