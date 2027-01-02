// The phone's own navigation (at 700 px wide or less, where phone.css hides both rails): a bar with the Reader, the open
// tabs and a Menu. Tabs lists what is open, as a phone's browser does, since there is no room for tab strips; Menu holds
// the other places, the Reader's tools while reading, and what is needed less often.

import { h } from "../dom";
import { isReading, panes, restore, type TabKind } from "../document/grid";
import { tabList } from "../gridhook";
import { icon } from "../icons";
import { startList } from "../onboarding";
import { closePopover, togglePopover } from "../popover";
import { loadPref, state } from "../state";
import { openReport } from "../views/report";
import type { PlaceId } from "../shellwords";
import { syncNow } from "../syncstate";
import { indicator } from "../syncwords";
import { onRailTools } from "./railtools";
import type { RailTool } from "./railtools";

export interface PhoneHooks {
  go(place: PlaceId): void;
  makeReader(): void; // the Reader holds the tabs, and is made when first needed
  settings(page?: string): void;
  help(): HTMLElement;
}

const PLACES: [PlaceId, string][] = [["search", "Search"], ["library", "Library"], ["work", "Documents"]];
const TAB_ICONS: Record<TabKind, string> = {
  bible: "reader", commentary: "quote", book: "library", note: "notes", sermon: "sermon", list: "list", library: "covers", work: "work", search: "search", new: "plus",
};

// savedTabs counts the tabs kept from last time, until the Reader is made and lists them.
function savedTabs(): number {
  return panes(restore(loadPref("glossa.grid", null))).reduce((n, p) => n + p.tabs.length, 0) || 1; // the Reader opens one when there is none
}

// tabBadge draws the number of open tabs in its box, which widens with the number. The number is placed by its drawn shape,
// not by the space its font keeps around it: a "1" is lopsided in most fonts, and each phone brings its own.
function tabBadge(text: string, family: string): SVGSVGElement {
  const NS = "http://www.w3.org/2000/svg";
  const make = (tag: string, attrs: Record<string, string | number>) => {
    const e = document.createElementNS(NS, tag);
    for (const [k, v] of Object.entries(attrs)) e.setAttribute(k, String(v));
    return e;
  };
  const size = 12, high = 22;
  const ctx = document.createElement("canvas").getContext("2d");
  let left = 0, right = 0, up = 0, down = 0;
  if (ctx && text) {
    ctx.font = `700 200px ${family}`; // measured large, as small sizes are rounded
    const m = ctx.measureText(text), k = size / 200;
    [left, right, up, down] = [-m.actualBoundingBoxLeft * k, m.actualBoundingBoxRight * k, m.actualBoundingBoxAscent * k, m.actualBoundingBoxDescent * k];
  }
  const wide = Math.max(high, 2 * Math.ceil((right - left) / 2 + 6));
  const svg = make("svg", { class: "tab-box", width: wide, height: high, viewBox: `0 0 ${wide} ${high}` }) as SVGSVGElement;
  const num = make("text", { x: wide / 2 - (left + right) / 2, y: high / 2 + (up - down) / 2, "font-size": size, "font-weight": 700, "font-family": family, fill: "currentColor", "text-rendering": "geometricPrecision" });
  num.textContent = text;
  svg.append(make("rect", { x: 1, y: 1, width: wide - 2, height: high - 2, rx: 6, fill: "none", stroke: "currentColor", "stroke-width": 2 }), num);
  return svg;
}

export function phoneBar(hooks: PhoneHooks) {
  let place: PlaceId = "reader";
  let tools: RailTool[] = [];
  onRailTools((list) => { tools = list; });
  const reading = () => place === "reader" || place === "study";
  const shownTab = () => tabList()?.tabs().find((t) => t.current);
  let lastRead = ""; // the tab last read from, which Reader goes back to

  const item = (ic: Node, label: string, run: () => void, attrs: Record<string, unknown> = {}) =>
    h("button", { type: "button", class: "phone-tab", onclick: run, ...attrs }, ic, h("span", {}, label));
  const popup = { "aria-haspopup": "dialog", "aria-expanded": "false" };
  // The Reader's tabs also hold searches, documents and notes. From those, and from other places, Reader goes to the text.
  const reader = item(icon("reader"), "Reader", () => {
    closePopover();
    hooks.go("reader");
    const tab = shownTab();
    if (tab && !isReading(tab.kind)) tabList()?.read(lastRead);
  });
  const count = h("span", { class: "tab-count", "aria-hidden": "true" });
  const tabs = item(count, "Tabs", () => { hooks.makeReader(); togglePopover(tabs, tabSheet, { label: "Open tabs", className: "phone-sheet" }); }, popup);
  const menu = item(icon("menu"), "Menu", () => togglePopover(menu, menuSheet, { label: "Menu", className: "phone-sheet" }), popup);

  const row = (ic: Node, label: string, run: () => void) =>
    h("button", { type: "button", class: "phone-row", onclick: () => { closePopover(); run(); } }, ic, h("span", {}, label));
  const caption = (t: string) => h("div", { class: "menu-cap" }, t);

  function paintCount() {
    const n = tabList()?.tabs().length ?? savedTabs();
    count.replaceChildren(tabBadge(n ? String(n) : "", getComputedStyle(document.body).fontFamily));
    tabs.setAttribute("aria-label", n ? `Tabs, ${n} open` : "Tabs");
  }
  // Reader is marked only while a Bible, commentary or book is on the screen. Menu opens a sheet and is not a place.
  function paintReader() {
    const tab = shownTab();
    if (tab && isReading(tab.kind)) lastRead = tab.id;
    if (reading() && (!tab || isReading(tab.kind))) reader.setAttribute("aria-current", "page");
    else reader.removeAttribute("aria-current");
  }
  document.addEventListener("glossa:pane-changed", () => { paintCount(); paintReader(); });
  paintCount();

  function tabSheet(): HTMLElement {
    const list = h("div", { class: "menu-list" });
    const draw = () => {
      const t = tabList();
      if (!t) return;
      const open = t.tabs();
      list.replaceChildren(
        h("div", { class: "phone-sheet-head" }, h("h2", {}, "Open tabs"),
          t.canReopen() ? h("button", { type: "button", class: "phone-pill", onclick: () => { closePopover(); t.reopen(); hooks.go("reader"); } }, icon("undo"), h("span", {}, "Reopen last")) : ""),
        ...open.map((x) => {
          const go = row(icon(TAB_ICONS[x.kind]), x.label, () => { t.select(x.id); hooks.go("reader"); });
          if (x.current) go.setAttribute("aria-current", "true");
          return h("div", { class: "phone-tab-row" }, go,
            h("button", { type: "button", class: "icon-btn phone-tab-close", "aria-label": `Close ${x.label}`, onclick: () => { t.close(x.id); draw(); } }, icon("close")));
        }),
        open.length ? "" : h("p", { class: "hint" }, "Nothing is open."),
        h("button", { type: "button", class: "primary phone-main", onclick: () => { closePopover(); t.add(); hooks.go("reader"); } }, icon("plus"), h("span", {}, "New tab")));
    };
    draw();
    return list;
  }

  function menuSheet(): HTMLElement {
    // Grid presets arrange panes side by side, which a phone has no room for.
    // Nor on the new tab page, which has no text to set, find in or report on.
    const blank = [...document.querySelectorAll(".view.reader .doc-newtab")].some((e) => e.getClientRects().length > 0);
    const mine = reading() && !blank ? tools.filter((t) => t.id !== "grid") : [];
    // The pane's own ⋯ is not in the narrow top bar (phone.css), so it opens from here.
    const paneMenu = document.querySelector<HTMLElement>(".topbar .reader-controls > [aria-label='Pane menu']");
    const sync = indicator(syncNow.status);
    // What is used most comes first: the places, then this page's tools, with Settings and Help last and always in one spot.
    const order = ["aa", "find", "more"];
    const rank = (t: RailTool) => { const i = order.indexOf(t.id); return i < 0 ? order.length - 1 : i; };
    const tile = (ic: string, label: string, run: () => void) => row(icon(ic), label, run);
    // What More holds on a computer is listed here row by row, so nothing is a sheet behind a sheet.
    const rows = [...mine].sort((a, b) => rank(a) - rank(b)).flatMap((t) => t.entries
      ? t.entries().map((e) => {
        const r = row(icon(e.icon), e.label, e.run);
        r.disabled = !!e.off;
        return r;
      })
      : [row(t.icon ? icon(t.icon) : h("span", { class: "rail-aa", "aria-hidden": "true" }, t.glyph ?? ""),
        t.id === "find" ? "Find on this page" : t.label, () => t.run(menu, () => {}))]);
    const passage = state.parsed?.osis;
    if (mine.length && passage) rows.splice(mine.filter((t) => !t.entries).length, 0, row(icon("report"), "Passage report", () => openReport("passage", passage)));
    if (mine.length && paneMenu) rows.push(row(icon("more"), "More for this tab…", () => paneMenu.click()));
    if (sync) rows.push(row(icon("sync"), sync.label, () => hooks.settings("sync")));
    return h("div", { class: "menu-list" },
      startList(),
      h("div", { class: "phone-places" }, PLACES.map(([p, label]) =>
        item(icon(p), label, () => { closePopover(); hooks.go(p); }, p === place ? { "aria-current": "page" } : {}))),
      mine.length ? caption("This page") : null,
      rows.length ? h("div", { class: "phone-group phone-tools" }, rows) : null,
      h("div", { class: "phone-pair" }, tile("sliders", "Settings", () => hooks.settings()),
        tile("help", "Help", () => void togglePopover(menu, hooks.help, { label: "Help" }))));
  }

  return {
    el: h("nav", { class: "phone-bar", "aria-label": "Places" }, reader, tabs, menu),
    setContext(p: PlaceId) {
      place = p;
      paintReader();
    },
  };
}
