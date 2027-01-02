// Reader: today's reading as one line (Read mode only), then the study grid (document/studygrid.ts). Study mode shows the whole grid, with
// only the pane tabs above the panes; Read mode shows the selected pane's document alone, full width, under a slim bar with
// that pane's place controls. Search in what is open, Bibles, reading settings, grid presets and ⋯ are tools on the left rail
// (shell/rail.ts, set here with setRailTools). Switching keeps your place because the same view stays mounted.

import { audioAvailable, listenTo, refreshAudio } from "../audioplayer";
import { showTimelineFor } from "./timeline";
import { Message, afterCommand } from "../api";
import { segmented, settingRow } from "../controls";
import { button, h } from "../dom";
import { icon } from "../icons";
import { studyGrid } from "../document/studygrid";
import { setOpener } from "../document/open";
import { openGridPresets, setGridPresets } from "../gridhook";
import { todayCard } from "../plancard";
import { closePopover, popoverOpen, togglePopover } from "../popover";
import { bookZoom, currentLayout, setBookZoom, setLayout } from "../booklayout";
import { ReadingPrefs, SPACINGS, TEXT_SIZES, focusing, gridButtonPlace, stepSize } from "../shellwords";
import { navigate, onPrefs, prefs, setPrefs, state } from "../state";
import { onPhone, saveLabel } from "../phone";
import { MoreEntry, RailTool, setRailTools } from "../shell/railtools";
import { openReport } from "./report";
import { sidebar } from "./sidebar";

const NOTHING_TO_PRINT = "Select a pane with a passage, book or note to print.";

export function readerView() {
  const msg = new Message();
  const side = sidebar();
  const today = todayCard();
  // In Read mode the selected pane's reader controls (place, version, contents, ⋯) live in the slim top bar. Study has no bar.
  const controls = h("div", { class: "reader-controls", role: "group", "aria-label": "Reader controls for the selected pane", hidden: true });
  const grid = studyGrid({
    mode: () => prefs.reading.mode,
    defaultTab: () => ({ kind: "bible" }),
    controls,
  });
  setGridPresets((anchor) => grid.presets(anchor));
  setOpener((spec) => grid.open(spec));

  // Reader and Study are separate places on the left rail (shell/rail.ts); this view is the one reading area under both, so
  // the Reader's book and position and Study's panes and tabs are both still here after switching. The mode is set by the rail.
  // For a note or a sermon the Reader is Focus: only that page shows, at the full width of the window, and it stays editable.
  // The rail and the sidebar are hidden (style.css); the rail slides in over the page when the pointer reaches the left edge or
  // with Alt+0 or F6 (shell/rail.ts, whatever the user's Hide setting), and Esc puts it away. Esc with the rail hidden leaves, to Study.
  const isFocus = () => focusing(prefs.reading.mode, grid.selectedKind());
  function syncMode() {
    const on = isFocus();
    el.toggleAttribute("data-focus", on);
    document.querySelector(".shell")?.toggleAttribute("data-focus", on && !el.hidden);
    syncBar();
    syncTools();
  }
  document.addEventListener("keydown", (e) => {
    if (e.key !== "Escape" || e.defaultPrevented || e.ctrlKey || e.altKey || e.metaKey || e.shiftKey || !isFocus() || el.hidden) return;
    if (popoverOpen() || document.querySelector("dialog[open]")) return;
    e.preventDefault();
    navigate("study");
    grid.focus();
  });

  // The rail's tools --------------------------------------------------------------------------------
  function readingSettings(anchor: HTMLElement, onClose: () => void) {
    togglePopover(anchor, () => readingControls(showsBook()), { label: "Reading settings", side: "right", onClose });
  }
  // Grid presets on the rail (the default); when "Grid presets on the rail" is off they are in More.
  function gridPresets(anchor: HTMLElement) {
    openGridPresets(anchor);
  }
  // What More holds, in two groups: tools for the passage, then output and reading plans. A phone lists
  // them in its Menu (shell/phonebar.ts), which has the passage report as a row of its own.
  function moreGroups(anchor: HTMLElement): MoreEntry[][] {
    const canPrint = !!grid.selectedView()?.menu?.print;
    const passage: (MoreEntry | null)[] = [
      onPhone() ? null : { icon: "report", label: "Passage report", run: () => { if (state.parsed) openReport("passage", state.parsed.osis); } },
      { icon: "notes", label: "Notes on this passage", run: () => side.notesHere() },
      { icon: "clock", label: "People, places and events", run: () => { if (state.parsed) showTimelineFor(state.parsed.display); } },
      audioAvailable() ? { icon: "headphones", label: "Listen to a recording", run: () => { closePopover(); listen(); } } : null,
    ];
    const other: (MoreEntry | null)[] = [
      { icon: "plan", label: "Reading plans", run: () => navigate("plans") },
      { icon: "print", label: saveLabel(), run: () => print(), off: canPrint ? undefined : NOTHING_TO_PRINT },
      gridButtonPlace(prefs.reading.mode, prefs.rail) === "toolbar" ? { icon: "grid", label: "Grid presets", run: () => { closePopover(); queueMicrotask(() => gridPresets(anchor)); } } : null,
    ];
    return [passage, other].map((g) => g.filter((e) => !!e));
  }
  function more(anchor: HTMLElement, onClose: () => void) {
    togglePopover(anchor, () => h("div", { class: "menu-list" }, moreGroups(anchor).flatMap((group, i) => [
      i ? h("hr", { class: "menu-sep" }) : null,
      ...group.flatMap((e) => {
        const b = button("", e.run, { disabled: !!e.off, title: e.off ?? null });
        b.append(icon(e.icon), e.label);
        return e.off ? [b, h("p", { class: "hint menu-hint" }, e.off)] : [b];
      }),
    ])), { label: "More", side: "right", menu: true, onClose });
  }
  // railTools says which tools the rail offers for the mode and the selected pane. Focus has none.
  function railTools(): RailTool[] {
    if (isFocus() || el.hidden) return [];
    const study = prefs.reading.mode === "study";
    const list: RailTool[] = [
    ];
    if (study && grid.selectedView()?.menu?.bibles) {
      list.push({ id: "bibles", group: "find", icon: "book-plus", label: "Bibles", popup: "dialog", run: (a) => grid.selectedView()?.menu?.bibles?.(a) });
    }
    if ((!study) || showsBook()) {
      list.push({ id: "aa", group: "layout", glyph: "Aa", label: "Reading settings", popup: "dialog", className: "aa-btn", run: readingSettings });
    }
    if (gridButtonPlace(prefs.reading.mode, prefs.rail) === "rail") {
      list.push({ id: "grid", group: "layout", icon: "grid", label: "Grid presets", popup: "dialog", className: "rail-grid", run: (a) => gridPresets(a) });
    }
    // With an audio plugin on, listening is one tap away beside a Bible. A phone's bar is full: there it is in More.
    if (audioAvailable() && !onPhone() && grid.selectedKind() === "bible") {
      list.push({ id: "listen", group: "find", icon: "headphones", label: "Listen", run: listen });
    }
    list.push({ id: "more", group: "layout", icon: "more", label: "More", popup: "menu", run: more, entries: () => moreGroups(document.body).flat() });
    return list;
  }
  function syncTools() {
    setRailTools(railTools());
  }
  function listen() {
    if (state.parsed) void listenTo(state.parsed.display);
  }
  // Turning a plugin on or off adds or takes away listening.
  const audioChanged = () => void refreshAudio().then(syncTools);
  afterCommand(audioChanged);
  queueMicrotask(audioChanged);

  // print is Print or save (Save as, where there is no printing) for the selected pane (also Ctrl+P); with nothing to print it says so.
  function print() {
    const p = grid.selectedView()?.menu?.print;
    if (p) p();
    else msg.info(NOTHING_TO_PRINT);
  }

  const bar = h("div", { class: "topbar", role: "group", "aria-label": "Reader", hidden: true }, controls,
    // Phone width only: the study tools are one tap away while reading.
    h("button", { type: "button", class: "icon-btn phone-only phone-study", "aria-label": "Study tools", onclick: () => document.dispatchEvent(new CustomEvent("glossa:study-tools")) }, icon("panel")));
  // The bar is there in Read mode only, and only while the selected pane has controls to put in it.
  function syncBar() {
    bar.hidden = prefs.reading.mode !== "read" || isFocus() || controls.hidden;
  }

  const el = h("div", { class: "view reader" },
    h("h1", { class: "sr-only" }, "Reader"),
    bar, today.el, msg.el, grid.el);

  // applyPrefs shows the mode, the reading settings and where the grid button goes.
  let lastMode = prefs.reading.mode;
  function applyPrefs() {
    const r = prefs.reading;
    el.dataset.mode = r.mode;
    queueMicrotask(fit);
    syncMode();
    el.style.setProperty("--text-size", `${r.size / 100}`);
    el.dataset.font = r.font;
    el.dataset.width = r.width;
    el.dataset.theme = r.theme;
    el.dataset.tagged = String(r.taggedWords);
    el.style.setProperty("--line-height", String(SPACINGS[r.spacing]));
    if (r.mode !== lastMode) {
      lastMode = r.mode;
      grid.render();
    }
  }
  // In Study mode the Aa tool is there while the selected pane shows a book (Pages / Scroll, PDF zoom).
  const showsBook = () => grid.selectedView()?.markScope?.()?.kind === "item";
  const syncAa = () => syncMode();
  document.addEventListener("glossa:pane-changed", syncAa);
  // A book's pane says what it holds once the book has opened.
  document.addEventListener("glossa:book-section", syncAa);
  // fit keeps the Read top bar on one line: first the section label shortens ("3 / 1070"), then the
  // contents and Bibles buttons move into the pane's ⋯ menu, and as a last resort the bar wraps.
  let fitting = false;
  function fit() {
    if (fitting) return;
    fitting = true;
    try {
      const over = () => bar.scrollWidth > bar.clientWidth + 1;
      delete bar.dataset.fit;
      for (const stage of ["compact", "menu", "wrap"]) {
        if (!over()) break;
        bar.dataset.fit = stage;
      }
    } finally {
      fitting = false;
    }
  }
  new ResizeObserver(() => fit()).observe(bar);
  new MutationObserver(() => { syncBar(); fit(); }).observe(controls, { childList: true, subtree: true, characterData: true, attributes: true, attributeFilter: ["hidden"] });
  document.addEventListener("glossa:pane-changed", fit);
  document.addEventListener("glossa:book-section", fit);

  onPrefs(applyPrefs);
  applyPrefs();

  async function show() {
    syncMode();
    void today.refresh();
  }

  return { el, show, print, focus: () => grid.focus() };
}

// readingControls are the Read mode settings, in the Aa popover and in Settings → Reading. The popover leaves out the
// rows about books and PDFs while there is no book on screen (book false).
export function readingControls(book = true): HTMLElement {
  const size = h("output", { "aria-live": "polite", class: "size-out" }, `${prefs.reading.size}%`);
  const set = (patch: Partial<ReadingPrefs>) => {
    setPrefs({ reading: { ...prefs.reading, ...patch } });
    size.textContent = `${prefs.reading.size}%`;
  };
  const choice = <K extends "font" | "width" | "spacing" | "theme">(key: K, label: string, hint: string | undefined, options: [ReadingPrefs[K], string][]) =>
    settingRow(label, hint, segmented({ label, value: prefs.reading[key], small: true, options, onChange: (v) => set({ [key]: v } as Partial<ReadingPrefs>) }));
  const stepper = h("div", { class: "stepper", role: "group", "aria-label": "Text size" },
    button("A−", () => set({ size: stepSize(prefs.reading.size, -1) }), { "aria-label": "Smaller text", title: `Smaller (down to ${TEXT_SIZES[0]}%)` }),
    size,
    button("A+", () => set({ size: stepSize(prefs.reading.size, 1) }), { "aria-label": "Larger text", title: `Larger (up to ${TEXT_SIZES[TEXT_SIZES.length - 1]}%)` }));
  const zoomOut = h("output", { "aria-live": "polite", class: "size-out" }, `${Math.round(bookZoom() * 100)}%`);
  const stepZoom = (d: number) => { zoomOut.textContent = `${Math.round(setBookZoom(Math.round((bookZoom() + d) * 10) / 10) * 100)}%`; };
  const zoom = h("div", { class: "stepper", role: "group", "aria-label": "PDF zoom" },
    button("−", () => stepZoom(-0.1), { "aria-label": "Zoom out" }), zoomOut, button("+", () => stepZoom(0.1), { "aria-label": "Zoom in" }));
  return h("div", { class: "pop-body reading-controls" },
    h("h2", { class: "pop-title" }, "Reading"),
    settingRow("Text size", undefined, stepper),
    choice("font", "Typeface", undefined, [["serif", "Book"], ["sans", "Plain"]]),
    choice("width", "Line length", undefined, [["narrow", "Comfortable"], ["wide", "Full width"]]),
    choice("spacing", "Line spacing", undefined, [["tight", "Tight"], ["normal", "Normal"], ["loose", "Loose"]]),
    choice("theme", "Page", "Read mode's own page colour.", [["auto", "App"], ["light", "Light"], ["sepia", "Sepia"], ["dark", "Dark"]]),
    !book ? null : settingRow("Books", "Scroll flows a book from start to end with no page turning. Kept on this device.", segmented({ label: "Books", value: currentLayout(), small: true,
      options: [["pages", "Pages"], ["scroll", "Scroll"]], onChange: (v) => setLayout(v) })),
    !book ? null : settingRow("PDF zoom", "How large a PDF's pages are drawn. Kept on this device.", zoom));
}
