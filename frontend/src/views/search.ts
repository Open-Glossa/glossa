// Search: one box over the installed Bibles, the library's books, the notes and the Greek and Hebrew words, with
// the results grouped and a chip to see one kind alone. Words that name a passage offer the passage, the books that
// cite it and the notes on it. The rail's search dropdown (searchdrop.ts) shows the best few of each as you type and
// opens this view for the rest.

import { installedBibles } from "../bibles";
import { bibleBooks, type BibleBook } from "../biblebooks";
import { collectionPicker } from "../collections";
import { openBook, type Locator } from "../document/open";
import { chip as tick } from "../controls";
import { Message, Module, Note, Ref, paramEnum, run } from "../api";
import { clear, field, h, select } from "../dom";
import { markSegments, type Column } from "../helpers";
import { icon } from "../icons";
import { navigate, setModules, setPassage, state } from "../state";
import { wordPage, type Word } from "./grammarsearch";
import { LexEntry, findWords, onePerLanguage } from "./findwords";
import { hitList, pager, summary, PAGE, type QueryResult } from "./librarysearch";
import { noteName, placeOf } from "../notes";
import { emptyState } from "../work";
import { firstLine } from "../workwords";
import { onPhone } from "../phone";

interface Hit {
  id: number;
  end: number;
  module: string;
  ref: string;
  text: string;
  snippet?: string;
  score: number;
  maybe?: boolean;
}

interface Speaker {
  name: string;
  verses: number;
}

const BOOK = "book:";

interface BookHit {
  item_id: string;
  file_id: string;
  title: string;
  heading?: string;
  locator: Locator;
  snippet: string;
}


const MODE_LABELS: Record<string, string> = {
  all: "All the words", any: "Any of the words", phrase: "Exact phrase", fts: "Search syntax",
};

export type SearchTab = "all" | "bibles" | "library" | "notes" | "languages";

const CHIPS: [SearchTab, string][] = [["all", "All"], ["bibles", "Bibles"], ["library", "Books"], ["notes", "Notes"], ["languages", "Languages"]];
const TRIES = ["love one another", "light of the world", "born again"];
const FEW = 3; // results of a kind shown under All
const WAIT_MS = 350; // pause in typing before searching

// Other parts of the app (the rail's search dropdown, the Reader's search box) search through
// searchFor; the Search view runs the words on the chip asked for when it is next shown.
let pending: { words: string; tab: SearchTab } | null = null;

export function searchFor(words: string, tab: SearchTab = "all") {
  if (!words.trim()) return;
  pending = { words: words.trim(), tab };
  navigate("search");
}

// openVerse shows a passage in the Reader, adding the Bible it was found in when it is not shown.
export async function openVerse(ref: string, module?: string): Promise<boolean> {
  const p = await run<Ref>("verse.parse", { ref }).catch(() => null);
  if (!p) return false;
  if (module && !state.modules.includes(module)) setModules([module, ...state.modules]);
  navigate("reader");
  setPassage(p.display, p);
  return true;
}

// Embedded is the Search view inside a study tab (document/searchdoc.ts): it has ids of its own, leaves
// searchFor's words to the Search page, and opens what it finds beside itself.
export interface Embedded {
  id: string;
  words: string; // searched for again when the tab is drawn
  keep(words: string): void;
  verse(ref: string, module?: string): Promise<boolean>;
  note(id: string): void;
}

const marked = (snippet: string) => markSegments(snippet).map((s) => (s.mark ? h("mark", {}, s.text) : s.text));

export function searchView(embed?: Embedded) {
  const goVerse = embed?.verse ?? openVerse;
  const msg = new Message();
  let tab: SearchTab = "all";
  let seq = 0;
  let timer = 0;
  let installed: Module[] = [];
  let books: BibleBook[] = [];

  const query = h("input", { type: "search", id: embed ? `search-q-${embed.id}` : "search-q", autocomplete: "off", "aria-label": "Search", placeholder: "Words or a passage" });
  const empty = h("button", { type: "button", class: "sq-clear", "aria-label": "Clear the search", hidden: true }, icon("close"));
  const sliders = h("button", { type: "button", class: "sq-sliders", "aria-label": "Filters", "aria-expanded": "false" }, icon("sliders"));

  // The filters: each set shows with the chip it narrows.
  const mode = select([], "all");
  paramEnum("bible.search", "mode").then((ms) => ms.forEach((m) => mode.append(h("option", { value: m, selected: m === "all" }, MODE_LABELS[m] ?? m))));
  const within = h("input", { type: "text", placeholder: "e.g. John, or Rom–Gal", autocomplete: "off" });
  const strong = h("input", { type: "text", placeholder: "e.g. G26", autocomplete: "off" });
  const modules = h("div", { class: "module-picker", role: "group", "aria-label": "Bibles to search" });
  const author = h("input", { type: "text", autocomplete: "off", placeholder: "Optional" });
  const names = h("datalist", { id: embed ? `search-speakers-${embed.id}` : "search-speakers" });
  const speaker = h("input", { type: "text", autocomplete: "off", placeholder: "e.g. Jesus, Paul, Ruth", list: names.id });
  const where = collectionPicker();
  const bibleFilters = h("div", { class: "sq-filter-set" },
    h("div", { class: "grid3" }, field("Only in", within, "Optional reference range"), field("Strong's number", strong, "Optional; for Bibles tagged with Strong's numbers")),
    modules);
  const bookFilters = h("div", { class: "sq-filter-set grid3" }, field("Author", author), where.el);
  const filters = h("div", { class: "sq-filters", hidden: true }, field("Match", mode), bibleFilters, bookFilters);

  // "Said by" has its own row, so asking for it does not bring the other filters, which would push the results away.
  const whoRow = h("div", { class: "sq-filters", hidden: true }, field("Said by", speaker, "Only what this person says"), names);
  const form = h("form", { role: "search", "aria-label": "Search" },
    h("div", { class: "sq-box" }, icon("search"), query, empty, sliders), whoRow, filters);
  const showWho = (asked = false) => {
    whoRow.hidden = tab === "library" || tab === "notes" || tab === "languages" || !(asked || speaker.value || !filters.hidden);
  };
  const chips = CHIPS.map(([id, label]) => h("button", { type: "button", "aria-pressed": "false", onclick: () => choose(id) }, label));
  const results = h("div", { class: "sq-results" });
  const said = h("p", { class: "sq-count", role: "status", "aria-live": "polite" });
  const list = h("div", {}, form, h("div", { class: "sq-chips", role: "group", "aria-label": "What to show" }, chips), msg.el, said, results);
  const page = h("div", { hidden: true }); // one word, or what belongs to a passage
  const el = h("div", { class: "view sq" }, h("h1", {}, "Search"), list, page);

  form.addEventListener("submit", (e) => {
    e.preventDefault();
    if (!onPhone()) return void search();
    (document.activeElement as HTMLElement | null)?.blur(); // puts the keyboard away
    // Open filters fill a phone's screen, so bring what was found up into view.
    void search().then(() => { if (!filters.hidden || !whoRow.hidden) said.scrollIntoView({ block: "start" }); });
  });
  // The form has other fields and no submit button, so Enter (the keyboard's search key) does not send it by itself.
  form.addEventListener("keydown", (e) => {
    if (e.key !== "Enter" || e.isComposing || !(e.target instanceof HTMLInputElement)) return;
    e.preventDefault();
    form.requestSubmit();
  });
  query.addEventListener("input", () => {
    clearTimeout(timer);
    empty.hidden = !query.value;
    timer = window.setTimeout(() => void search(), WAIT_MS);
  });
  empty.addEventListener("click", () => {
    put("");
    query.focus();
  });
  sliders.addEventListener("click", () => {
    filters.hidden = !filters.hidden;
    sliders.setAttribute("aria-expanded", String(!filters.hidden));
    showWho();
  });
  filters.addEventListener("change", () => void search());
  whoRow.addEventListener("change", () => void search());

  function put(words: string) {
    query.value = words;
    empty.hidden = !words;
    void search();
  }

  function choose(id: SearchTab) {
    tab = id;
    CHIPS.forEach(([c], i) => chips[i].setAttribute("aria-pressed", String(c === id)));
    const filtered = id !== "notes" && id !== "languages";
    sliders.hidden = !filtered;
    if (!filtered) filters.hidden = true;
    bibleFilters.hidden = id === "library";
    bookFilters.hidden = id === "bibles";
    showWho();
    void search();
  }

  // open shows a page over the results (a word, a passage's books); close goes back to them.
  function openPage(content: { el: HTMLElement; focus?(): void }) {
    clear(page, content.el);
    list.hidden = true;
    page.hidden = false;
    content.focus?.();
  }
  function closePage() {
    page.hidden = true;
    list.hidden = false;
    clear(page);
  }

  const keep = () => embed?.keep(query.value.trim());

  async function verse(ref: string, module?: string) {
    keep();
    if (!(await goVerse(ref, module))) msg.error(`Could not open ${ref}.`);
  }
  const openWord = (w: Word | null) => openPage(wordPage(w, closePage, (ref, module) => void verse(ref, module)));

  // Rows ----------------------------------------------------------------------------------------------

  function row(title: string, badge: string, text: (string | HTMLElement)[], open: () => void) {
    const link = h("button", { type: "button", class: "link", onclick: open }, title);
    return h("li", {}, h("div", { class: "row" }, link, badge ? h("span", { class: "badge" }, badge) : null), h("p", {}, text));
  }
  const verseRow = (hit: Hit) => row(hit.ref, [installed.find((m) => m.id === hit.module)?.abbreviation || hit.module,
    hit.maybe ? "may be the writer" : ""].filter(Boolean).join(" · "),
    marked(hit.snippet || hit.text), () => void verse(hit.ref, hit.module));
  const typedBookRow = (hit: BookHit) => row([hit.title, hit.heading].filter(Boolean).join(" · "), "book", marked(hit.snippet), () => {
    keep();
    navigate("reader");
    openBook({ itemId: hit.item_id, fileId: hit.file_id, locator: hit.locator });
  });
  const noteRow = (n: Note) => row(noteName(n), placeOf(n), [firstLine(n.body, 160)], () => {
    keep();
    if (embed) embed.note(n.id); else location.hash = `#notes/note/${n.id}`;
  });
  const tile = (title: string, sub: string, open: () => void) =>
    h("button", { type: "button", class: "sq-tile", onclick: open }, h("span", {}, h("strong", {}, title), h("span", { class: "hint" }, sub)), icon("chevron"));
  const wordCard = (w: Word & { times: number | null }) =>
    h("button", { type: "button", class: "sq-word", onclick: () => { keep(); openWord(w); } },
      h("span", {},
        h("span", { class: "row" }, h("strong", { dir: "auto" }, w.lemma), h("span", { class: "hint" }, w.translit)),
        h("span", { class: "hint" }, [w.strong.startsWith("H") ? "Hebrew" : "Greek", w.gloss].filter(Boolean).join(" · "))),
      !w.times ? null : h("span", { class: "hint" }, `${w.times}×`), icon("chevron"));

  function group(label: string, content: Node, all?: { label: string; tab: SearchTab }) {
    return h("section", { class: "sq-group" },
      h("div", { class: "sq-group-head" }, h("h2", {}, label),
        all ? h("button", { type: "button", class: "link", onclick: () => choose(all.tab) }, all.label) : null),
      content);
  }
  const rows = (items: Node[]) => h("ol", { class: "results" }, items);

  const nothing = (hint = "Try another word, or check the spelling.") => emptyState("search", "No matches", hint);

  // Finding -------------------------------------------------------------------------------------------

  async function findVerses(q: string) {
    const p: Record<string, unknown> = { mode: mode.value || "all", limit: 200 };
    if (q) p.query = q;
    if (strong.value.trim()) p.strong = strong.value.trim();
    if (speaker.value.trim()) p.speaker = speaker.value.trim();
    if (within.value.trim()) p.ref = within.value.trim();
    const chosen = [...modules.querySelectorAll<HTMLInputElement>("input:checked")].map((b) => b.value);
    const bookIds = chosen.filter((v) => v.startsWith(BOOK)).map((v) => v.slice(BOOK.length));
    const mods = chosen.filter((v) => !v.startsWith(BOOK));
    if (mods.length) p.modules = mods;
    // Books typed Bible are searched by their words only: a verse range or Strong's number applies to Bibles.
    const inBooks = bookIds.length > 0 && !!q && !p.strong && !p.ref && !p.speaker;
    const hits = bookIds.length > 0 && mods.length === 0 ? [] : (await msg.attempt(() => run<Hit[]>("bible.search", p))) ?? [];
    const bookHits = inBooks ? ((await msg.attempt(() => run<{ hits: BookHit[] }>("search.query", { query: q, mode: mode.value || "all", item_ids: bookIds, limit: 50 })))?.hits ?? []) : [];
    return { rows: [...bookHits.map(typedBookRow), ...hits.map(verseRow)], capped: hits.length === 200 };
  }

  function bookQuery(q: string, offset: number) {
    const p: Record<string, unknown> = { query: q, mode: mode.value || "all", limit: PAGE, offset };
    if (author.value.trim()) p.author = author.value.trim();
    if (where.value()) p.collection_id = where.value();
    return msg.attempt(() => run<QueryResult>("search.query", p));
  }

  const findNotes = async (q: string) => (await msg.attempt(() => run<Note[]>("note.search", { query: q, limit: 100 }))) ?? [];

  // noLexicon says whether there is nothing to look words up in, so the page can offer one.
  async function noLexicon() {
    const found = await Promise.all(["G26", "H157"].map((s) => run<LexEntry[]>("lexicon.lookup", { strong: s, limit: 1 }).catch(() => [])));
    return found.every((f) => f.length === 0);
  }

  function askSpeaker() {
    showWho(true);
    speaker.focus();
  }

  function start() {
    const tries = TRIES.map((w) => h("li", {}, h("button", { type: "button", onclick: () => put(w) }, w)));
    clear(results,
      tab === "languages" ? [
        h("p", { class: "hint" }, "Type a Greek or Hebrew word, or what it means in English."),
        tile("Search by grammar", "Every aorist passive, or a phrase", () => openWord(null)),
      ] : [group("Try", h("ul", { class: "plain sq-tries" }, tries)),
        tile("Search what someone said", "Words of Jesus, Paul, Ruth and others", askSpeaker)]);
  }

  async function passageStart(p: Ref) {
    const module = state.modules.find((id) => installed.some((m) => m.id === id)) ?? installed[0]?.id;
    const r = module ? await run<{ columns: Column[] }>("bible.parallel", { modules: [module], ref: p.osis }).catch(() => null) : null;
    const text = r?.columns[0]?.verses.slice(0, 4).map((v) => v.text).join(" ") ?? "";
    return [
      h("button", { type: "button", class: "sq-card", onclick: () => void verse(p.display) }, h("strong", {}, p.display), text ? h("span", {}, text) : null),
      tile("Books that cite it", "In your library", () => openPage(citing(p))),
      tile("Your notes on it", "Notes that mention this passage", () => openPage(notesOn(p))),
    ];
  }

  function pageHead(title: string) {
    return h("div", { class: "sq-word-head" },
      h("button", { type: "button", class: "sq-back", "aria-label": "Back to the results", onclick: closePage }, icon("prev")), h("h2", {}, title));
  }

  function citing(p: Ref) {
    const count = h("p", { class: "sq-count", role: "status" });
    const found = h("ol", { class: "results" });
    const more = h("div", {});
    async function load(offset: number) {
      count.textContent = "Searching…";
      const r = await msg.attempt(() => run<QueryResult>("search.refs", { ref: p.osis, limit: PAGE, offset }));
      if (!r) return void (count.textContent = "");
      count.textContent = summary(r, offset);
      clear(found, hitList(r.hits));
      found.start = offset + 1;
      clear(more, r.more || offset > 0 ? pager(offset, r.more, load) : r.hits.length ? null : nothing("No book in your library cites this passage."));
    }
    void load(0);
    return { el: h("div", {}, pageHead(`Books that cite ${p.display}`), count, found, more) };
  }

  function notesOn(p: Ref) {
    const count = h("p", { class: "sq-count", role: "status" }, "Searching…");
    const found = h("ol", { class: "results" });
    void msg.attempt(() => run<Note[]>("note.list", { ref: p.osis, limit: 100 })).then((notes) => {
      count.textContent = "";
      clear(found, (notes ?? []).map(noteRow));
      if (notes && !notes.length) found.replaceWith(emptyState("notes", "No notes yet", "You have no notes on this passage."));
    });
    return { el: h("div", {}, pageHead(`Your notes on ${p.display}`), count, found) };
  }

  async function search() {
    clearTimeout(timer);
    const mine = ++seq;
    const late = () => mine !== seq;
    const q = query.value.trim();
    closePage();
    msg.el.textContent = "";
    said.textContent = "";
    const inBibles = tab === "all" || tab === "bibles";
    const who = inBibles ? speaker.value.trim() : "";
    if (!q && !(inBibles && (strong.value.trim() || who))) return start();
    // A passage is letters followed by a number ("John 3", "Rom 8:28"); "1 John" alone is words.
    const passage = inBibles && !who && /\p{L}\.?\s*\d/u.test(q) && !/^[GH]\d+[a-z]?$/i.test(q)
      ? await run<Ref>("verse.parse", { ref: q }).catch(() => null) : null;
    if (late()) return;
    if (passage) {
      const shown = await passageStart(passage);
      if (!late()) clear(results, shown);
      return;
    }
    said.textContent = "Searching…";
    // Only Bibles know who is speaking.
    if (tab === "all" && !who) {
      // The original words are looked up for a word or two, not for a whole sentence.
      const [verses, words, found, notes] = await Promise.all([
        findVerses(q), q && q.split(/\s+/).length <= 2 ? findWords(q, 8) : [], q ? bookQuery(q, 0) : undefined, q ? findNotes(q) : [],
      ]);
      if (late()) return;
      const hits = found?.hits ?? [];
      const groups = [
        verses.rows.length ? group("Bibles", rows(verses.rows.slice(0, FEW)),
          verses.rows.length > FEW ? { label: `All ${verses.rows.length}${verses.capped ? "+" : ""}`, tab: "bibles" } : undefined) : null,
        words.length ? group("Languages", h("div", {}, onePerLanguage(words).map(wordCard)),
          words.length > 2 ? { label: `All ${words.length}`, tab: "languages" } : undefined) : null,
        hits.length ? group("Books", rows(hitList(hits.slice(0, FEW))),
          hits.length > FEW ? { label: `All ${hits.length}${found?.more ? "+" : ""}`, tab: "library" } : undefined) : null,
        notes.length ? group("Notes", rows(notes.slice(0, FEW).map(noteRow)),
          notes.length > FEW ? { label: `All ${notes.length}`, tab: "notes" } : undefined) : null,
      ].filter((g) => g !== null);
      said.textContent = "";
      clear(results, groups.length ? groups : nothing());
    } else if (inBibles) {
      const verses = await findVerses(q);
      if (late()) return;
      const n = verses.rows.length;
      const best = q || strong.value.trim() ? "best" : "first";
      said.textContent = n === 0 ? "" : `${n} ${n === 1 ? "match" : "matches"}${verses.capped ? ` (showing the ${best} 200 Bible verses)` : ""}`;
      if (who) {
        said.append(n ? " " : "", `where ${who} speaks. `, h("button", { type: "button", class: "link", onclick: () => { speaker.value = ""; showWho(); void search(); } }, "Anyone"));
        if (!n) said.firstChild!.textContent = "Nothing ";
      }
      clear(results, n ? rows(verses.rows) : nothing(who ? "Try other words, or another name." : undefined));
    } else if (tab === "library") {
      const found = h("ol", { class: "results" });
      const more = h("div", {});
      const load = async (offset: number) => {
        const r = await bookQuery(q, offset);
        if (late()) return;
        if (!r) return void (said.textContent = "");
        said.textContent = summary(r, offset);
        clear(found, hitList(r.hits));
        found.start = offset + 1;
        clear(more, r.more || offset > 0 ? pager(offset, r.more, load) : r.hits.length ? null : nothing());
      };
      clear(results, found, more);
      await load(0);
    } else if (tab === "notes") {
      const notes = await findNotes(q);
      if (late()) return;
      said.textContent = notes.length === 0 ? "" : `${notes.length}${notes.length === 100 ? "+" : ""} ${notes.length === 1 ? "note" : "notes"}`;
      clear(results, notes.length ? rows(notes.map(noteRow)) : nothing());
    } else {
      const words = await findWords(q, 16);
      const none = words.length === 0 && (await noLexicon());
      if (late()) return;
      said.textContent = "";
      clear(results, none ? emptyState("search", "No lexicon yet", "Looking words up needs a Greek or Hebrew lexicon.",
        h("button", { type: "button", class: "primary", onclick: () => { location.hash = "#bibles"; } }, "Get a lexicon"))
        : [words.length ? words.map(wordCard) : nothing("No Greek or Hebrew word found."), tile("Search by grammar", "Every aorist passive, or a phrase", () => openWord(null))]);
    }
  }

  let restored = false;
  async function show() {
    let asked = embed ? null : pending;
    if (!embed) pending = null;
    else if (!restored && embed.words) asked = { words: embed.words, tab: "all" };
    restored = true;
    if (asked) {
      query.value = asked.words;
      empty.hidden = false;
    }
    void where.reload();
    installed = await installedBibles();
    books = await bibleBooks();
    if (!names.childElementCount) {
      const who = await run<Speaker[]>("bible.speakers", {}).catch(() => []);
      clear(names, who.map((s) => h("option", { value: s.name })));
    }
    const checked = new Set([...modules.querySelectorAll<HTMLInputElement>("input:checked")].map((b) => b.value));
    clear(modules, h("span", { class: "hint" }, installed.length || books.length ? "Bibles:" : "No Bibles installed."),
      installed.map((m) => tick({ label: m.abbreviation || m.id, title: m.name, value: m.id, checked: checked.size ? checked.has(m.id) : true })),
      books.map((b) => tick({ label: `${b.title} · book`, title: `${b.title}, a library book typed Bible`, value: BOOK + b.id, checked: checked.size ? checked.has(BOOK + b.id) : true })));
    if (asked) choose(asked.tab);
  }

  choose("all");
  return { el, show, focus: () => query.focus() };
}
