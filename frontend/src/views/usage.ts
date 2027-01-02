// The two counting tools of Study tools: the words that come back in a passage (bible.repeats, in the Passage
// tab) and where in the Bible one word is used and in what company (bible.spread, in the Word tab).

import { run } from "../api";
import { button, clear, h } from "../dom";
import { getMore } from "./bibles";

export interface RepeatedWord {
  strong: string; lemma?: string; translit?: string; gloss?: string; count: number; refs: string[]; in_books: number;
}
export interface Repeats {
  words: RepeatedWord[];
  verses: { ref: string; words: { text: string; gloss?: string; strong?: string }[] }[];
}

// The most repeated words get a colour each; more than this and the colours stop telling them apart.
const COLOURS = ["yellow", "green", "blue", "pink", "purple", "orange"];
// The list stays short so the verses are near; the rest are a press away.
const SHOWN = 8;

// wordName is how a repeated word is shown: in its own language, or by what is known of it.
export const wordName = (w: { strong: string; lemma?: string; translit?: string }): string => w.lemma || w.translit || w.strong;

export function fetchRepeats(ref: string): Promise<Repeats> {
  return run<Repeats>("bible.repeats", { ref });
}

// needsText offers the Greek or Hebrew text the counting reads, when that is what is missing. With quiet the offer is a
// link, for a place that already has its one main button.
export function needsText(error: unknown, hebrew: boolean, quiet = false): HTMLElement {
  const message = error instanceof Error ? error.message : String(error);
  const language = hebrew ? "Hebrew" : "Greek";
  // Not having the text yet is where everyone starts, so it is said plainly, not as an error.
  if (!/Hebrew or Greek text/.test(message)) return h("div", {}, h("p", { class: "hint" }, message));
  return h("div", {}, h("p", { class: "hint" }, `Counting words needs a ${language} text.`),
    button(`Get a ${language} text`, () => getMore("bible", hebrew ? "TAHOT" : "TAGNT", true), { class: quiet ? "link passage-get" : "primary" }));
}

export function repeatsView(r: Repeats, go: (ref: string) => void, study: (w: RepeatedWord) => void): HTMLElement {
  const text = h("div", { class: "repeat-text" });
  const colour = new Map(r.words.slice(0, COLOURS.length).map((w, i) => [w.strong, COLOURS[i]]));
  let only: string | null = null;
  const rows: HTMLButtonElement[] = [];
  const chosen = h("p", { class: "repeat-chosen" });

  function mark() {
    clear(text, r.verses.map((v) => {
      const ref = h("button", { type: "button", class: "link repeat-ref" }, v.ref.replace(/^.*\s/, ""));
      ref.setAttribute("aria-label", `Go to ${v.ref}`);
      ref.addEventListener("click", () => go(v.ref));
      return h("p", { dir: "auto" }, ref, " ", v.words.map((w) => {
        const on = !!w.strong && (only ? w.strong === only : colour.has(w.strong));
        // A Hebrew word joined to the next by a maqaf has no space after it.
        const space = w.text.endsWith("־") ? "" : " ";
        return [on ? h("span", { class: `rep rep-${colour.get(w.strong!) ?? "yellow"}` },
          h("bdi", {}, w.text), w.gloss ? h("small", {}, w.gloss) : null) : h("bdi", {}, w.text), space];
      }));
    }));
    for (const b of rows) b.setAttribute("aria-pressed", String(b.dataset.strong === only));
    const w = r.words.find((x) => x.strong === only);
    clear(chosen, w ? button(`Study ${w.lemma || w.strong} across the Bible →`, () => study(w), { class: "link" }) : null);
  }

  const list = h("ul", { class: "plain repeat-words" }, r.words.map((w) => {
    const b = h("button", { type: "button", class: "repeat-word", "aria-pressed": "false" },
      h("span", { class: `repeat-dot ${colour.has(w.strong) ? `rep-${colour.get(w.strong)}` : ""}`, "aria-hidden": "true" }),
      h("span", { class: "repeat-lemma" }, h("bdi", {}, w.lemma || w.strong), w.gloss ? h("span", { class: "hint" }, ` ${w.gloss}`) : null),
      h("strong", {}, `${w.count}×`),
      h("span", { class: "hint repeat-book" }, `${w.in_books.toLocaleString()} in the book`)) as HTMLButtonElement;
    b.dataset.strong = w.strong;
    b.addEventListener("click", () => { only = only === w.strong ? null : w.strong; mark(); });
    rows.push(b);
    return h("li", {}, b);
  }));

  const more = button(`Show all ${r.words.length}`, () => {
    list.querySelectorAll("li").forEach((li) => { li.hidden = false; });
    more.remove();
  }, { class: "link" });
  list.querySelectorAll("li").forEach((li, i) => { li.hidden = i >= SHOWN; });

  mark();
  return h("div", { class: "repeats" },
    r.words.length ? [h("p", { class: "hint" }, "Choose a word to see only that one."), list, r.words.length > SHOWN ? more : null, chosen, text]
      : h("p", { class: "hint" }, "No word of substance comes twice in this passage."));
}

interface SpreadCount { book?: string; name: string; count: number; total: number }
interface Companion { strong: string; lemma?: string; translit?: string; gloss?: string; together: number; verses: number }
interface Spread { count: number; books: SpreadCount[]; groups: SpreadCount[]; companions: Companion[] }

// bars draws counts against the largest; the rate lets a short book be compared with a long one.
function bars(rows: SpreadCount[], label: string): HTMLElement {
  const top = Math.max(1, ...rows.map((r) => r.count));
  return h("table", { class: "spread-bars", "aria-label": label },
    h("tbody", {}, rows.map((r) => h("tr", {},
      h("th", { scope: "row" }, r.name),
      h("td", { class: "spread-bar" }, h("span", { style: `width:${(100 * r.count) / top}%` })),
      h("td", { class: "num" }, r.count.toLocaleString()),
      h("td", { class: "num hint", title: "Times in every 10,000 words" }, ((10000 * r.count) / r.total).toFixed(r.count ? 1 : 0))))));
}

export function spreadView(strong: string, open: boolean, choose: (w: Companion) => void): HTMLElement {
  const el = h("div", {});
  const box = h("details", { class: "spread", open }, h("summary", {}, "Across the Bible"), el);
  let counted = false;
  // Counting reads a whole testament, so it waits until it is asked for.
  function count() {
    if (counted || !box.open) return;
    counted = true;
    clear(el, h("p", { class: "hint" }, "Counting…"));
    void run<Spread>("bible.spread", { strong }).then((r) => {
      if (!r.count) return void clear(el, h("p", { class: "hint" }, "Not found in the Greek or Hebrew text."));
      const used = r.books.filter((b) => b.count);
      clear(el,
        h("p", { class: "hint" }, "Times used, then times in every 10,000 words."),
        bars(r.groups, "By kind of book or writer"),
        h("details", {}, h("summary", {}, `By book (${used.length} of ${r.books.length})`), bars(used, "By book")),
        r.companions.length ? [
          h("h4", {}, "Often in the same verse"),
          h("ul", { class: "plain companions" }, r.companions.map((c) => {
            const b = h("button", { type: "button", class: "repeat-word" },
              h("span", { class: "repeat-lemma" }, h("bdi", {}, c.lemma || c.strong), c.gloss ? h("span", { class: "hint" }, ` ${c.gloss}`) : null),
              h("span", { class: "hint" }, `${c.together} verses`));
            b.addEventListener("click", () => choose(c));
            return h("li", {}, b);
          })),
        ] : null);
    }).catch((e) => clear(el, needsText(e, strong.startsWith("H"))));
  }
  box.addEventListener("toggle", count);
  count();
  return box;
}
