// Study tools, the panel on the right beside whatever is open. Its tabs are Passage (views/passage.ts), Word,
// Compare and AI chat (views/chat.ts); Settings → Reading chooses which show and in what order. It
// opens and closes with the toggle on the right rail (shell/rightrail.ts), Ctrl+. and its own close button. Tools
// follow the passage in the Reader and load only while they are visible. At phone width it is a sheet.

import { bibleBooks as bibleTypedBooks, bookRows, openAt } from "../biblebooks";
import { installedBibles } from "../bibles";
import { chip } from "../controls";
import { Message, Module, Ref, run } from "../api";
import { button, clear, h } from "../dom";
import { icon } from "../icons";
import { Column, alignColumns, verseParts } from "../helpers";
import { WordInfo } from "../markup";
import { openInStudy } from "../document/open";
import { selectedMarkScope, selectedTab } from "../gridhook";
import { DOC_EVENT, activeDoc } from "../activedoc";
import { MarkScope, highlightsPanel } from "../highlightspanel";
import { Focus, focusOf } from "../sidebarwords";
import type { AttachSpec } from "../chatwords";

// fitTabs decides which tabs show in the strip: all of them when they fit, otherwise as many as fit
// beside the "more" button, always including the chosen one. Returns indices in original order.
export function fitTabs(widths: number[], selected: number, avail: number, moreW: number): number[] {
  const all = widths.map((_, i) => i);
  if (widths.reduce((a, b) => a + b, 0) <= avail) return all;
  let room = avail - moreW;
  const keep = new Set<number>();
  if (selected >= 0 && selected < widths.length) { keep.add(selected); room -= widths[selected]; }
  for (const i of all) {
    if (keep.has(i)) continue;
    if (widths[i] > room) break;
    keep.add(i);
    room -= widths[i];
  }
  return all.filter((i) => keep.has(i));
}

// bookOf is the book of the Bible in a displayed reference, such as "1 John" in "1 John 3:16".
function bookOf(display: string): string {
  return display.replace(/\s+\d+([:.]\d+)?([-–].*)?$/, "").trim() || display;
}
import { noteName, notesPanel } from "../notes";
import { TOOLS, ToolId, activeTool, placeTool, visibleTools } from "../shellwords";
import { insertIndex, markInsert } from "../document/drag";
import { loadPref, navigate, onPassage, onPrefs, prefs, savePref, setPassage, setPrefs, state } from "../state";
import { passagePanel } from "./passage";
import { wordPanel } from "./study";
import { chatPanel } from "./chat";

interface Tool {
  el: HTMLElement;
  refresh?(): void | Promise<void>;
  stale: boolean;
}

// The library books typed Bible, asked for at most once a minute: the notes needs them only when a book is focused.
let bibleBookIds: { at: number; ids: Set<string> } | null = null;
async function bibleBookSet(): Promise<Set<string>> {
  if (!bibleBookIds || Date.now() - bibleBookIds.at > 60000) bibleBookIds = { at: Date.now(), ids: new Set((await bibleTypedBooks()).map((b) => b.id)) };
  return bibleBookIds.ids;
}

// notesFocus is what the focused pane shows, for the notes: the passage of a Bible, a book, a note or a sermon.
async function notesFocus(): Promise<Focus | null> {
  const sel = selectedTab();
  if (sel) return focusOf(sel.tab, sel.ref, sel.tab.kind === "book" ? await bibleBookSet() : new Set());
  // The grid is not on screen: a note or sermon page of Documents may be.
  const d = activeDoc();
  const id = d?.id();
  return d && id ? { kind: "doc", docKind: d.kind, id, title: d.title() } : null;
}

async function go(ref: string) {
  const p = await run<Ref>("verse.parse", { ref }).catch(() => null);
  if (!p) return;
  setPassage(p.display, p);
  navigate("reader");
}

function makeSidebar() {
  const word = wordPanel(go);
  const notes = notesPanel({
    scope: () => (state.parsed ? { ref: state.parsed.osis, display: state.parsed.display } : null),
    focus: notesFocus,
    openTab: (n) => openInStudy({ kind: "note", target: n.id, title: noteName(n) }),
  });
  const compare = comparePanel();
  let title: () => void = () => {};
  const allLink = button("All highlights in Documents →", () => navigate("highlights"), { class: "card-link" });
  const hls = highlightsPanel({
    scope: () => (selectedMarkScope() as MarkScope | null) ?? (state.parsed ? { kind: "bible", book: bookOf(state.parsed.display) } : null),
    footer: h("div", { class: "hl-foot" }, allLink),
  });
  const passage = passagePanel({ notes, highlights: hls, word: (w) => { open("word"); void word.showWord(w, undefined, true); }, go });
  const chat = chatPanel();
  const tools: Record<ToolId, Tool> = {
    // The chat checks the assistant's settings each time it is shown.
    chat: { el: chat.el, stale: true, refresh: () => { tools.chat.stale = true; return chat.refresh(); } },
    passage: { el: passage.el, stale: true, refresh: () => passage.refresh() },
    word: { el: word.el, stale: false },
    compare: { el: compare.el, stale: true, refresh: () => compare.refresh() },
  };

  const tablist = h("div", { class: "tool-tabs", role: "tablist", "aria-label": "Study tools" });
  const panels = h("div", { class: "tool-panels" });
  const tabs = new Map<ToolId, HTMLButtonElement>();
  const panelEls = new Map<ToolId, HTMLElement>();
  for (const t of TOOLS) {
    const tool = tools[t.id];
    const b = h("button", { type: "button", role: "tab", id: `tool-tab-${t.id}`, "aria-controls": `tool-panel-${t.id}` }, t.label);
    b.addEventListener("click", () => select(t.id, true));
    // Drag a tool's tab along the row to reorder it, or press Ctrl+Shift+PageUp or PageDown on it.
    b.draggable = true;
    b.addEventListener("dragstart", (e) => {
      draggedTool = t.id;
      e.dataTransfer?.setData("text/plain", t.label);
      if (e.dataTransfer) e.dataTransfer.effectAllowed = "move";
      setTimeout(() => { if (draggedTool) b.classList.add("dragging"); });
    });
    b.addEventListener("dragend", endToolDrag);
    b.addEventListener("keydown", (e) => {
      const by = e.key === "PageUp" ? -1 : e.key === "PageDown" ? 1 : 0;
      if (by && e.ctrlKey && e.shiftKey && !e.altKey) {
        e.preventDefault();
        const next = stripIds()[stripIds().indexOf(t.id) + by];
        if (next) { reorder(t.id, next, by > 0); tabs.get(t.id)?.focus(); }
        return;
      }
      const d = e.key === "ArrowRight" ? 1 : e.key === "ArrowLeft" ? -1 : 0;
      if (!d) return;
      e.preventDefault();
      const strip = stripIds();
      const i = strip.indexOf(t.id) + d;
      if (overflowIds.length && (i >= strip.length || i < 0)) { moreBtn.focus(); return; }
      const next = strip[(i + strip.length) % strip.length];
      select(next, false);
      tabs.get(next)?.focus();
    });
    tabs.set(t.id, b);
    const panel = h("section", { id: `tool-panel-${t.id}`, class: "tool-panel", role: "tabpanel", "aria-labelledby": b.id, tabindex: "-1" }, tool.el);
    panelEls.set(t.id, panel);
    panels.append(panel);
  }

  let draggedTool: ToolId | null = null;
  function reorder(id: ToolId, target: ToolId, after: boolean) {
    const tools = placeTool(prefs.sidebar.tools, id, target, after);
    if (tools !== prefs.sidebar.tools) setPrefs({ sidebar: { ...prefs.sidebar, tools } });
  }
  const stripTabs = () => [...tablist.querySelectorAll<HTMLElement>('[role="tab"]')];
  const toolIndex = (x: number) => insertIndex(stripTabs().map((b) => b.getBoundingClientRect()), x);
  function endToolDrag() {
    draggedTool = null;
    markInsert(stripTabs(), null);
    for (const b of tabs.values()) b.classList.remove("dragging");
  }
  tablist.addEventListener("dragover", (e) => {
    if (!draggedTool) return;
    e.preventDefault();
    if (e.dataTransfer) e.dataTransfer.dropEffect = "move";
    markInsert(stripTabs(), toolIndex(e.clientX));
  });
  tablist.addEventListener("dragleave", (e) => { if (!tablist.contains(e.relatedTarget as Node)) markInsert(stripTabs(), null); });
  tablist.addEventListener("drop", (e) => {
    const id = draggedTool;
    if (!id) return;
    e.preventDefault();
    const strip = stripIds();
    const index = toolIndex(e.clientX);
    endToolDrag();
    const target = strip[Math.min(index, strip.length - 1)];
    if (target) reorder(id, target, index >= strip.length);
  });

  let overflowIds: ToolId[] = [];
  const stripIds = () => [...tablist.querySelectorAll<HTMLButtonElement>('[role="tab"]')].map((b) => b.id.replace("tool-tab-", "") as ToolId);
  const moreBtn = h("button", { type: "button", class: "tool-more", "aria-haspopup": "menu", "aria-expanded": "false", "aria-label": "More tools", title: "More tools" }, "⋯");
  const menu = h("div", { class: "tool-more-menu", role: "menu", "aria-label": "More tools" });
  menu.hidden = true;
  moreBtn.hidden = true;

  function closeMenu(refocus: boolean) {
    if (menu.hidden) return;
    menu.hidden = true;
    moreBtn.setAttribute("aria-expanded", "false");
    if (refocus) moreBtn.focus();
  }
  function openMenu() {
    menu.hidden = false;
    moreBtn.setAttribute("aria-expanded", "true");
    menu.querySelector<HTMLElement>("button")?.focus();
  }
  moreBtn.addEventListener("click", () => (menu.hidden ? openMenu() : closeMenu(false)));
  moreBtn.addEventListener("keydown", (e) => {
    if (e.key === "ArrowDown" || e.key === "ArrowUp") { e.preventDefault(); openMenu(); }
    else if (e.key === "ArrowLeft" || e.key === "ArrowRight") {
      e.preventDefault();
      const strip = stripIds();
      const id = strip[e.key === "ArrowLeft" ? strip.length - 1 : 0];
      if (id) { select(id, false); tabs.get(id)?.focus(); }
    } else if (e.key === "Escape") closeMenu(false);
  });
  menu.addEventListener("keydown", (e) => {
    const items = [...menu.querySelectorAll<HTMLButtonElement>("button")];
    const i = items.indexOf(document.activeElement as HTMLButtonElement);
    if (e.key === "Escape") { e.preventDefault(); e.stopPropagation(); closeMenu(true); }
    else if (e.key === "ArrowDown") { e.preventDefault(); items[(i + 1) % items.length]?.focus(); }
    else if (e.key === "ArrowUp") { e.preventDefault(); items[(i - 1 + items.length) % items.length]?.focus(); }
    else if (e.key === "Tab") closeMenu(false);
  });
  document.addEventListener("pointerdown", (e) => {
    if (!menu.hidden && !menu.contains(e.target as Node) && !moreBtn.contains(e.target as Node)) closeMenu(false);
  });

  const head = h("div", { class: "rightbar-head" }, tablist, moreBtn, menu);
  // The passage being read names the panel.
  const heading = h("h2", { class: "rightbar-title" });
  title = () => { heading.textContent = state.parsed?.display ?? "Study tools"; };
  title();
  const top = h("div", { class: "rightbar-top" }, heading,
    h("button", { type: "button", class: "icon-btn phone-close", "aria-label": "Close the study tools", onclick: () => setOpen(false) }, icon("close")));
  const el = h("aside", { class: "rightbar", "aria-label": "Study tools", id: "rightbar" }, top, head, panels);

  // layoutTabs shows as many tabs as fit and puts the rest in the overflow menu.
  let shownIds: ToolId[] = [];
  function layoutTabs() {
    if (!shownIds.length || head.clientWidth === 0) return;
    const current = activeTool(prefs.sidebar.tools, prefs.sidebar.tool);
    const cs = getComputedStyle(head);
    const inner = head.clientWidth - parseFloat(cs.paddingLeft) - parseFloat(cs.paddingRight);
    tablist.replaceChildren(...shownIds.map((id) => tabs.get(id)!));
    moreBtn.hidden = false;
    const moreW = moreBtn.offsetWidth + (parseFloat(cs.columnGap) || 0);
    const widths = shownIds.map((id) => tabs.get(id)!.offsetWidth);
    const keep = fitTabs(widths, shownIds.indexOf(current), inner, moreW);
    const inStrip = new Set(keep.map((i) => shownIds[i]));
    overflowIds = shownIds.filter((id) => !inStrip.has(id));
    tablist.replaceChildren(...shownIds.filter((id) => inStrip.has(id)).map((id) => tabs.get(id)!));
    moreBtn.hidden = overflowIds.length === 0;
    menu.replaceChildren(...overflowIds.map((id) => {
      const b = h("button", { type: "button", role: "menuitem", tabindex: "-1" }, TOOLS.find((t) => t.id === id)?.label ?? id);
      b.addEventListener("click", () => { closeMenu(false); select(id, false); tabs.get(id)?.focus(); });
      return b;
    }));
    if (!overflowIds.length) closeMenu(false);
  }
  new ResizeObserver(() => layoutTabs()).observe(head);

  function render() {
    const p = prefs.sidebar;
    el.hidden = !p.open;
    document.body.classList.toggle("sidebar-open", p.open);
    const shown = visibleTools(p.tools);
    const current = activeTool(p.tools, p.tool);
    shownIds = shown;
    tablist.replaceChildren(...shown.map((id) => tabs.get(id)!));
    for (const t of TOOLS) {
      const on = t.id === current;
      const b = tabs.get(t.id)!;
      b.setAttribute("aria-selected", String(on));
      b.tabIndex = on ? 0 : -1;
      panelEls.get(t.id)!.hidden = !on;
    }
    if (shown.length === 0) {
      tablist.replaceChildren(h("span", { class: "hint" }, "No tools chosen."));
      moreBtn.hidden = true;
    }
    if (p.open) {
      load(current);
      layoutTabs();
    }
  }

  function load(id: ToolId) {
    const t = tools[id];
    if (t.stale && t.refresh) {
      t.stale = false;
      void t.refresh();
    }
  }

  function select(id: ToolId, focusPanel: boolean) {
    setPrefs({ sidebar: { ...prefs.sidebar, tool: id, open: true } });
    if (focusPanel) panelEls.get(id)?.focus();
  }

  function setOpen(open: boolean) {
    setPrefs({ sidebar: { ...prefs.sidebar, open } });
    if (!open) document.dispatchEvent(new CustomEvent("glossa:sidebar-closed"));
  }

  // open shows the sidebar, on a tool when one is named (showing it if Settings had hidden it).
  function open(id?: ToolId) {
    let tools = prefs.sidebar.tools;
    if (id && !visibleTools(tools).includes(id)) tools = tools.map((t) => (t.id === id ? { ...t, shown: true } : t));
    setPrefs({ sidebar: { ...prefs.sidebar, tools, open: true, tool: id ?? prefs.sidebar.tool } });
  }

  // Passage follows the selected pane, and changes made anywhere.
  const passageStale = () => {
    tools.passage.stale = true;
    if (prefs.sidebar.open && activeTool(prefs.sidebar.tools, prefs.sidebar.tool) === "passage") load("passage");
  };
  document.addEventListener("glossa:pane-changed", passageStale);
  // A note or sermon page changes which notes are related; reload only when the focus is something else.
  const notesFollow = () => {
    void notes.focusChanged().then((changed) => { if (changed) passageStale(); });
  };
  document.addEventListener(DOC_EVENT, notesFollow);
  window.addEventListener("hashchange", () => window.setTimeout(notesFollow, 300)); // a page of Documents draws just after the address changes
  document.addEventListener("glossa:book-section", passageStale);
  document.addEventListener("glossa:marks-changed", passageStale);

  // Settings → Assistant changes the assistant: the chat (when it is the tool shown) reads its settings again now.
  document.addEventListener("glossa:assistant-changed", () => {
    tools.chat.stale = true;
    if (prefs.sidebar.open && activeTool(prefs.sidebar.tools, prefs.sidebar.tool) === "chat") load("chat");
  });

  onPassage(() => {
    title();
    for (const t of Object.values(tools)) if (t.refresh) t.stale = true;
    if (prefs.sidebar.open) load(activeTool(prefs.sidebar.tools, prefs.sidebar.tool));
  });
  onPrefs(render);
  render();

  return {
    el,
    open,
    toggle: () => setOpen(!prefs.sidebar.open),
    isOpen: () => prefs.sidebar.open,
    // notesHere shows the notes on the passage being read, not a note left open in the tool.
    notesHere() {
      open("passage");
      passage.showNotes();
    },
    // askAbout opens the AI chat with something attached as a chip ("Ask about this"); the chat is tied to nothing else.
    async askAbout(spec: AttachSpec) {
      open("chat");
      await chat.refresh();
      await chat.attachTo(spec);
    },
    showWord(w: WordInfo) {
      open("word");
      void word.showWord(w);
    },
    newNote(text: string) {
      open("passage");
      passage.create(text);
    },
    // newNoteOn starts a note on a place in a book.
    newNoteOn(place: { itemId: string; title: string; locator: Record<string, unknown> }) {
      open("passage");
      passage.createOn(place);
    },
  };
}

let instance: ReturnType<typeof makeSidebar> | null = null;

// sidebar is the one Study tools panel; the shell places it and the Reader asks it to show things.
export function sidebar() {
  return (instance ??= makeSidebar());
}

// Compare shows the passage in several Bibles, verse by verse.
const COMPARE_KEY = "glossa.compare";

function comparePanel() {
  const msg = new Message();
  const picker = h("div", { class: "module-picker", role: "group", "aria-label": "Bibles to compare" });
  const body = h("div", { class: "compare", "aria-live": "polite" });
  const bookBox = h("div");
  const el = h("div", {}, picker, bookBox, msg.el, body);
  let modules: Module[] = [];
  let seq = 0;

  function chosen(): string[] {
    const saved = loadPref<string[] | null>(COMPARE_KEY, null);
    const ids = (saved ?? modules.map((m) => m.id)).filter((id) => modules.some((m) => m.id === id));
    return ids;
  }

  function renderPicker() {
    const on = new Set(chosen());
    clear(picker, modules.map((m) => {
      return chip({ label: m.abbreviation || m.id, title: m.name, value: m.id, checked: on.has(m.id), onChange: () => {
        savePref(COMPARE_KEY, [...picker.querySelectorAll<HTMLInputElement>("input:checked")].map((b) => b.value));
        void draw();
      } });
    }));
  }

  async function draw() {
    const n = ++seq;
    const p = state.parsed;
    const ids = chosen();
    if (!p) return void clear(body, h("p", { class: "empty" }, "Open a passage in the Reader to compare Bibles."));
    if (modules.length < 2) return void clear(body, h("p", { class: "empty" }, "Compare needs two or more Bibles. Add them from Library → Get Bibles."));
    if (ids.length === 0) return void clear(body, h("p", { class: "empty" }, "Choose the Bibles to compare."));
    clear(body, h("p", { class: "hint" }, `Comparing ${p.display}…`));
    const r = await msg.attempt(() => run<{ columns: Column[] }>("bible.parallel", { modules: ids, ref: p.osis }));
    if (n !== seq || !r) return;
    const names = r.columns.map((c) => modules.find((m) => m.id === c.module)?.abbreviation || c.module);
    clear(body, h("h3", {}, p.display), alignColumns(r.columns).map((row) => {
      const { chapter, verse } = verseParts(row.base);
      return h("div", { class: "compare-verse" },
        h("h4", {}, `${chapter}:${verse}`),
        h("dl", {}, row.cells.map((v, i) => v ? [h("dt", {}, names[i]), h("dd", {}, v.text)] : null)));
    }));
  }

  async function refresh() {
    modules = await installedBibles();
    renderPicker();
    void bibleTypedBooks().then((bs) => clear(bookBox, bs.length ? bookRows(bs, (b) => void openAt(b, state.parsed?.display ?? "", msg, true)) : null));
    await draw();
  }

  return { el, refresh };
}
