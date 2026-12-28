// One Greek or Hebrew word and where it occurs, narrowed by its grammar (bible.grammar). Without a word, the grammar
// alone is searched. More words can be added to make a phrase, each placed against the one before. The lists follow
// the language, so only the grammar that language has is offered.

import { Message, paramEnum, run } from "../api";
import { clear, h, select } from "../dom";
import { markSegments } from "../helpers";
import { icon } from "../icons";
import { emptyState } from "../work";

export interface Word {
  strong: string;
  lemma: string;
  translit: string;
  gloss: string;
}

interface GrammarResult {
  words: number;
  verses: number;
  books: { book: string; name: string; words: number }[];
  hits: { module: string; ref: string; text: string; snippet?: string; words: { word: string; lemma?: string; gloss?: string; parsing?: string }[] }[];
}

type Language = "greek" | "hebrew";

// The questions asked first, in the order they are asked; the others wait under More.
const FIELDS: { param: string; label: string; only?: Language; first?: boolean }[] = [
  { param: "pos", label: "Part of speech", first: true },
  { param: "stem", label: "Stem", only: "hebrew", first: true },
  { param: "form", label: "Verb form", only: "hebrew", first: true },
  { param: "tense", label: "Tense", only: "greek", first: true },
  { param: "voice", label: "Voice", only: "greek", first: true },
  { param: "mood", label: "Mood", only: "greek", first: true },
  { param: "case", label: "Case", only: "greek" },
  { param: "person", label: "Person" },
  { param: "gender", label: "Gender" },
  { param: "number", label: "Number" },
  { param: "state", label: "State", only: "hebrew" },
];

// Where a further word of a phrase is, counted from the one before (bible.grammar's "where").
const PLACES: [string, string][] = [["next", "Next word"], ["near", "Within 5 words"], ["after", "Later in the verse"], ["verse", "Anywhere in the verse"]];
const MAX_MORE = 4;

// grammarLists is one word's grammar choices.
function grammarLists(changed: () => void) {
  return FIELDS.map((f) => {
    const list = select([["", f.label]], "");
    list.setAttribute("aria-label", f.label);
    void paramEnum("bible.grammar", f.param).then((vs) => vs.forEach((v) => list.append(h("option", { value: v }, v))));
    list.addEventListener("change", changed);
    return { ...f, list };
  });
}

type Lists = ReturnType<typeof grammarLists>;

// follow offers only the grammar the language has.
function follow(lists: Lists, language: string) {
  for (const l of lists) {
    l.list.hidden = !!l.only && l.only !== language;
    if (l.list.hidden) l.list.value = "";
  }
}

function chosen(lists: Lists): Record<string, string> {
  return Object.fromEntries(lists.filter((l) => l.list.value).map((l) => [l.param, l.list.value]));
}

// phraseWord is a further word of the phrase: where it is, the word itself if a particular one is wanted, and its grammar.
function phraseWord(changed: () => void, remove: () => void) {
  const where = select(PLACES, "next");
  where.setAttribute("aria-label", "Where it is");
  const text = h("input", { type: "text", placeholder: "Any word", "aria-label": "Word, in Greek or Hebrew", dir: "auto", autocomplete: "off" });
  where.addEventListener("change", changed);
  text.addEventListener("change", changed);
  const lists = grammarLists(changed);
  const more = h("button", { type: "button", class: "sq-more", "aria-expanded": "false" }, "More");
  const rest = h("div", { class: "sq-pills", hidden: true }, lists.filter((l) => !l.first).map((l) => l.list));
  more.addEventListener("click", () => {
    rest.hidden = !rest.hidden;
    more.setAttribute("aria-expanded", String(!rest.hidden));
  });
  const drop = h("button", { type: "button", class: "sq-more", "aria-label": "Remove this word" }, "Remove");
  const el = h("div", { class: "sq-then", role: "group", "aria-label": "A further word" },
    h("div", { class: "sq-pills" }, where, text, lists.filter((l) => l.first).map((l) => l.list), more, drop), rest);
  const row = {
    el, lists, text,
    // value is the word as bible.grammar takes it, or null while nothing about it is chosen.
    value() {
      const p: Record<string, string> = chosen(lists);
      if (text.value.trim()) p.word = text.value.trim();
      return Object.keys(p).length ? { ...p, where: where.value } : null;
    },
  };
  drop.addEventListener("click", remove);
  return row;
}

export function wordPage(word: Word | null, back: () => void, open: (ref: string, module: string) => void) {
  const msg = new Message();
  const language = select([["greek", "Greek"], ["hebrew", "Hebrew"]], word?.strong.startsWith("H") ? "hebrew" : "greek");
  language.setAttribute("aria-label", "Language");
  const within = h("input", { type: "text", placeholder: "Only in, e.g. Rom–Gal", "aria-label": "Only in this passage", autocomplete: "off" });
  const lists = grammarLists(() => void find());
  const books = h("div", { class: "row grammar-books", role: "group", "aria-label": "Matches by book" });
  const rest = h("div", { class: "sq-pills", hidden: true }, within);
  const more = h("button", { type: "button", class: "sq-more", "aria-expanded": "false" }, "More");
  const first = h("div", { class: "sq-pills" }, word ? null : language);
  for (const l of lists) (l.first ? first : rest).append(l.list);
  rest.append(books);
  first.append(more);
  more.addEventListener("click", () => {
    rest.hidden = !rest.hidden;
    more.setAttribute("aria-expanded", String(!rest.hidden));
  });
  within.addEventListener("change", () => void find());

  const extra: ReturnType<typeof phraseWord>[] = [];
  const phrase = h("div", {});
  const add = h("button", { type: "button", class: "sq-more sq-add" }, "Add a word");
  add.addEventListener("click", () => {
    const row = phraseWord(() => void find(), () => {
      extra.splice(extra.indexOf(row), 1);
      row.el.remove();
      add.hidden = false;
      add.focus();
      void find();
    });
    follow(row.lists, language.value);
    extra.push(row);
    phrase.append(row.el);
    add.hidden = extra.length >= MAX_MORE;
    row.text.focus();
  });

  const count = h("p", { class: "sq-count", role: "status", "aria-live": "polite" });
  const results = h("ol", { class: "results" });

  const followAll = () => [lists, ...extra.map((row) => row.lists)].forEach((l) => follow(l, language.value));
  language.addEventListener("change", () => { followAll(); void find(); });
  followAll();

  let seq = 0;
  async function find() {
    const mine = ++seq;
    const p: Record<string, unknown> = {};
    if (word) p.word = word.strong;
    if (within.value.trim()) p.ref = within.value.trim();
    Object.assign(p, chosen(lists));
    const then = extra.map((row) => row.value()).filter((v) => v !== null);
    if (then.length) p.then = then;
    clear(books);
    clear(results);
    if (!word && !lists.some((l) => l.list.value)) return void (count.textContent = then.length ? "Choose grammar for the first word." : "Choose some grammar.");
    // Grammar that both languages share would otherwise match the other testament too.
    if (!p.ref && !word) p.ref = language.value === "hebrew" ? "Gen–Mal" : "Matt–Rev";
    count.textContent = "Searching…";
    const res = await msg.attempt(() => run<GrammarResult>("bible.grammar", p));
    if (mine !== seq) return;
    if (!res) return void (count.textContent = "");
    count.textContent = res.words === 0 ? ""
      : `${res.words} ${res.words === 1 ? "time" : "times"} in ${res.verses} ${res.verses === 1 ? "verse" : "verses"}` +
        (res.hits.length < res.verses ? ` (showing the first ${res.hits.length})` : "");
    clear(books, res.books.length > 1 ? res.books.map((b) => {
      const chip = h("button", { type: "button", class: "badge", title: `Search only in ${b.name}` }, `${b.name} ${b.words}`);
      chip.addEventListener("click", () => {
        within.value = b.name;
        rest.hidden = false;
        more.setAttribute("aria-expanded", "true");
        void find();
      });
      return chip;
    }) : []);
    if (res.words === 0) return void clear(results, h("li", {}, emptyState("search", "No matches", "Try fewer grammar choices.")));
    clear(results, res.hits.map((hit) => {
      const link = h("button", { type: "button", class: "link" }, hit.ref);
      link.addEventListener("click", () => open(hit.ref, hit.module));
      return h("li", {},
        h("div", { class: "row" }, link),
        h("p", { dir: "auto" }, markSegments(hit.snippet || hit.text).map((s) => (s.mark ? h("mark", {}, s.text) : s.text))),
        // With a word chosen the line above says it all; grammar alone needs to say which words matched.
        word && !p.then ? null : hit.words.map((w) => h("p", { class: "hint" },
          h("bdi", {}, w.word), " · ", h("bdi", {}, w.lemma ?? ""), w.gloss ? ` “${w.gloss}”` : "", w.parsing ? ` · ${w.parsing}` : "")));
    }));
  }

  const backButton = h("button", { type: "button", class: "sq-back", "aria-label": "Back to the results", onclick: back }, icon("prev"));
  const el = h("div", {},
    h("div", { class: "sq-word-head" }, backButton, word
      ? [h("h2", { dir: "auto" }, word.lemma), h("span", { class: "hint" }, [word.translit, word.gloss].filter(Boolean).join(" · "))]
      : h("h2", {}, "Search by grammar")),
    first, rest, phrase, add, msg.el, count, results);
  void find();
  return { el, focus: () => backButton.focus() };
}
