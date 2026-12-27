// The screens the phone's Back button walks through (mobile.ts): a place, or a tab of the Reader, and how many passage
// jumps deep that tab was. Chapter steps and scrolling are not screens.

import { tabList } from "./gridhook";

export interface Screen {
  route: string; // "#reader", "#notes", "#library" …
  tab: string; // the Reader's tab, when the route is the Reader
  jumps: number; // passage-back steps behind the shown passage (document/bible.ts)
}

const MAX = 30;
const same = (a: Screen | undefined, b: Screen) => !!a && a.route === b.route && a.tab === b.tab && a.jumps === b.jumps;

export class Trail {
  private list: Screen[] = [];

  // visit records what is shown. Going to the screen before this one, as a page's own back button does, is going back.
  visit(s: Screen): void {
    if (same(this.list[this.list.length - 1], s)) return;
    if (same(this.list[this.list.length - 2], s)) this.list.pop();
    else this.list.push(s);
    this.list.splice(0, this.list.length - MAX);
  }

  // back shows the screen before this one with open, passing over those that are gone, such as a closed tab.
  back(open: (s: Screen) => boolean): boolean {
    for (let i = this.list.length - 2; i >= 0; i--) {
      if (!open(this.list[i])) continue;
      this.list.length = i + 1;
      return true;
    }
    return false;
  }
}

// routeOf is the part of an address that names a screen. The Reader goes by several; Settings steps back through its own pages.
export function routeOf(hash: string): string {
  const head = hash.replace(/^#/, "").split("/")[0];
  if (!head || head === "reader" || head === "study" || head === "passage") return "#reader";
  return head === "settings" || head === "commands" ? "#settings" : hash;
}

const passageBack = () => [...document.querySelectorAll<HTMLElement>(".topbar .passage-back:not([hidden])")].find((b) => !b.closest("[hidden]"));
const jumps = () => Number(passageBack()?.dataset.depth ?? 0);

function now(): Screen {
  const route = routeOf(location.hash);
  if (route !== "#reader") return { route, tab: "", jumps: 0 };
  return { route, tab: tabList()?.tabs().find((t) => t.current)?.id ?? "", jumps: jumps() };
}

function open(s: Screen): boolean {
  if (s.tab && !tabList()?.tabs().some((t) => t.id === s.tab)) return false;
  const elsewhere = routeOf(location.hash) !== s.route;
  if (elsewhere) location.hash = s.route;
  if (s.tab) tabList()?.select(s.tab);
  const rewind = () => { for (let i = jumps(); i > s.jumps; i--) passageBack()?.click(); };
  // A new address is shown a moment later, and the passage box of a hidden Reader cannot be pressed.
  if (s.route === "#reader") elsewhere ? setTimeout(rewind, 50) : rewind();
  return true;
}

const SETTLE_MS = 400; // opening a note shows the Reader first and its tab a moment later
const trail = new Trail();
let timer = 0;

function record(): void {
  clearTimeout(timer);
  timer = 0;
  trail.visit(now());
}

export function watchTrail(): void {
  const later = () => {
    clearTimeout(timer);
    timer = window.setTimeout(record, SETTLE_MS);
  };
  for (const e of ["glossa:place", "glossa:pane-changed"]) document.addEventListener(e, later);
  window.addEventListener("hashchange", later);
  later();
}

export function trailBack(): boolean {
  if (timer) record();
  return trail.back(open);
}
