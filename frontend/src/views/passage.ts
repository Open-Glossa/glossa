// The Passage tab of Study tools: your notes, highlights, commentaries, cross-references and repeated words for
// what you are reading, a few lines of each. "All" opens that list in full (notes.ts, highlightspanel.ts, views/study.ts),
// with a button back to the overview.

import { run } from "../api";
import { installedBibles } from "../bibles";
import { button, clear, h } from "../dom";
import type { WordInfo } from "../markup";
import { icon } from "../icons";
import { Column } from "../helpers";
import { noteName, notesPanel } from "../notes";
import { highlightsPanel } from "../highlightspanel";
import { state } from "../state";
import { getMore } from "./bibles";
import { firstLine } from "../workwords";
import { peekPassage, relatedPanel } from "./study";
import { Repeats, fetchRepeats, needsText, repeatsView, wordName } from "./usage";

type Part = "notes" | "highlights" | "commentaries" | "crossrefs" | "repeats";

interface Account { title: string; here: string; others: string[] }

export function passagePanel(deps: { notes: ReturnType<typeof notesPanel>; highlights: ReturnType<typeof highlightsPanel>; go: (ref: string) => void; word: (w: WordInfo) => void }) {
  const { notes, highlights, go } = deps;
  const related = relatedPanel(go);
  const overview = h("div", { class: "passage-overview", "aria-live": "polite" });
  const back = h("button", { type: "button", class: "crumb crumb-back passage-back", title: "Back to the passage" }, icon("prev"), h("span", {}, "Passage"));
  const full = h("div", { class: "passage-full", hidden: true }, back);
  const el = h("div", { class: "passage" }, overview, full);
  let part: Part | null = null;
  let seq = 0;
  const repeats = h("div", { class: "study", "aria-live": "polite" });
  const views: Record<Part, HTMLElement> = { notes: notes.el, highlights: highlights.el, commentaries: related.el, crossrefs: related.el, repeats };

  const load = (p: Part) => p === "notes" ? notes.refresh() : p === "highlights" ? highlights.refresh()
    : p === "repeats" ? showRepeats() : related.showPassage(state.parsed?.osis ?? null, state.parsed?.display, p);

  // Books from the 40th on are Greek; before that, Hebrew.
  const hebrew = () => (state.parsed?.start ?? 0) < 40_000_000;

  let asked = 0;
  async function showRepeats() {
    const n = ++asked;
    const p = state.parsed;
    if (!p) return void clear(repeats, h("p", { class: "hint" }, "Open a passage to see these."));
    clear(repeats, h("p", { class: "hint" }, "Counting…"));
    const r = await fetchRepeats(p.osis).then((x) => repeatsView(x, go, (w) => deps.word({ text: wordName(w), strongs: [w.strong] })), (e) => needsText(e, hebrew()));
    if (n === asked) clear(repeats, h("h3", {}, `Repeated in ${p.display}`), r);
  }

  function open(p: Part) {
    part = p;
    clear(full, back, views[p]);
    overview.hidden = true;
    full.hidden = false;
  }

  function show(p: Part) {
    open(p);
    void load(p);
  }

  async function home() {
    part = null;
    full.hidden = true;
    overview.hidden = false;
    await notes.showList(); // saves a note left open
    await draw();
  }
  back.addEventListener("click", () => void home().then(() => overview.querySelector<HTMLElement>("button")?.focus()));

  // create starts a note: on a reference, or on the passage being read.
  function create(ref?: string) {
    show("notes");
    notes.create(ref);
  }

  function section(name: string, p: Part, total: number, item: Node | null, none: string | Node): HTMLElement {
    const all = button(total ? `All ${total}` : "Open", () => show(p), { class: "link passage-all", "aria-label": total ? `All ${total}: ${name}` : `Open ${name}` });
    return h("section", { class: "passage-section", "data-part": p },
      h("div", { class: "passage-head" }, h("h3", {}, name), all),
      item ?? (typeof none === "string" ? h("p", { class: "hint" }, none) : none));
  }

  // missing says a study tool has nothing here, with the way to get something for it.
  const missing = (text: string, label: string) =>
    h("div", {}, h("p", { class: "hint" }, text), button(label, () => getMore("commentary"), { class: "link passage-get" }));

  function item(title: string, text: string, click: () => void): HTMLElement {
    const line = firstLine(text.replace(/<\/?u>/g, ""), 110);
    const b = h("button", { type: "button", class: "passage-item" },
      h("span", { class: "passage-item-title" }, title), line ? h("span", { class: "passage-item-text" }, line) : null);
    b.addEventListener("click", click);
    return b;
  }

  // verseText is the words of a reference in the first chosen Bible, for the cross-reference shown.
  async function verseText(ref: string): Promise<string> {
    const mods = await installedBibles();
    const module = state.modules.find((m) => mods.some((x) => x.id === m)) ?? mods[0]?.id;
    if (!module) return "";
    const r = await run<{ columns: Column[] }>("bible.parallel", { modules: [module], ref }).catch(() => null);
    return r?.columns[0]?.verses[0]?.text ?? "";
  }

  // repeated is the overview's line about them: the three most repeated, or how to get what counting needs.
  function repeated(r: Repeats | Error | null): HTMLElement | null {
    if (!r) return null;
    if (r instanceof Error) return needsText(r, hebrew(), true);
    if (!r.words.length) return null;
    return item(r.words.slice(0, 3).map((w) => `${wordName(w)} ${w.count}×`).join(", "),
      r.words.slice(0, 3).map((w) => w.gloss).join(", "), () => show("repeats"));
  }

  // elsewhere lists the other Gospels' accounts of what this passage tells, when it is in a Gospel.
  function elsewhere(accounts: Account[]): HTMLElement | null {
    if (!accounts.length) return null;
    return h("section", { class: "passage-section", "data-part": "gospels" },
      h("div", { class: "passage-head" }, h("h3", {}, "In the other Gospels")),
      accounts.map((a) => h("div", { class: "passage-account" },
        h("span", { class: "passage-item-text" }, a.title),
        h("span", { class: "passage-refs" }, a.others.map((ref) => button(ref, () => go(ref), { class: "link passage-item-title" }))))));
  }

  async function draw() {
    const n = ++seq;
    const p = state.parsed;
    const [mine, marks, found, again, accounts] = await Promise.all([notes.peek(), highlights.peek(), p ? peekPassage(p.osis) : null,
      p ? fetchRepeats(p.osis).catch((e: unknown) => e as Error) : null,
      p ? run<Account[]>("bible.gospel_parallels", { ref: p.osis }).catch(() => []) : []]);
    const x = found?.crossref ?? null;
    const words = x ? await verseText(x.to) : "";
    if (n !== seq) return;
    const here = p ? "" : "Open a passage to see these.";
    const note = mine.first;
    const add = h("button", { type: "button", class: "primary passage-add", "aria-keyshortcuts": "Alt+N" }, icon("plus"), h("span", {}, "Add a note"));
    add.addEventListener("click", () => create());
    clear(overview,
      elsewhere(accounts),
      section("Your notes", "notes", mine.total,
        note ? item(noteName(note), note.body, () => { open("notes"); notes.openNote(note.id); }) : null, "No notes here yet."),
      section("Highlights", "highlights", marks.total, marks.first ? item(marks.first.where, marks.first.text, () => show("highlights")) : null,
        marks.place ? `None in ${marks.place} yet.` : "Open a Bible or a book to see these."),
      section("Repeated words", "repeats", again && !(again instanceof Error) ? again.words.length : 0,
        repeated(again), here || "No word of substance comes twice here."),
      section("Commentaries", "commentaries", found?.commentaries ?? 0,
        found?.commentary ? item(found.commentary.name, found.commentary.text, () => show("commentaries")) : null, here || missing("No commentary covers this passage.", "Get a commentary")),
      section("Cross-references", "crossrefs", found?.crossrefs ?? 0,
        x ? item(x.to_ref, words, () => go(x.to)) : null, here || missing("No cross-references for this passage.", "Get cross-references")),
      add);
  }

  // Alt+N adds a note from the overview too; the notes list has its own.
  document.addEventListener("keydown", (e) => {
    if (e.altKey && !e.ctrlKey && e.key.toLowerCase() === "n" && overview.offsetParent !== null && !document.querySelector(".work-view:not([hidden])")) {
      e.preventDefault();
      create();
    }
  });

  return {
    el,
    create,
    // refresh redraws whichever is on screen.
    async refresh() { if (part) await load(part); else await draw(); },
    showNotes() { open("notes"); void notes.showList(); },
    createOn(place: { itemId: string; title: string; locator: Record<string, unknown> }) { open("notes"); notes.createOn(place); },
  };
}
