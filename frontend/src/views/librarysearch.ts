// Hits in the library's books, from searching their words (search.query) or the passages they cite
// (search.refs). Each hit opens in the reader's book pane at its locator.

import { h } from "../dom";
import { markSegments } from "../helpers";
import { navigate } from "../state";
import { Locator, openBook } from "../document/open";

export interface BookHit {
  item_id: string;
  title: string;
  authors: string[];
  file_id: string;
  format: string;
  online: boolean;
  heading?: string;
  locator: Locator;
  snippet: string;
  cites?: string;
}

export interface QueryResult {
  hits: BookHit[];
  more: boolean;
  incomplete: string[];
}

export const PAGE = 50;

export function hitList(hits: BookHit[]) {
  return hits.map((hit) => {
    const open = h("button", { type: "button", class: "link", disabled: !hit.online }, hit.title || "Untitled");
    open.addEventListener("click", () => {
      navigate("reader");
      openBook({ itemId: hit.item_id, fileId: hit.file_id, locator: hit.locator });
    });
    const where = hit.locator.page ? `page ${hit.locator.page}` : hit.heading ?? "";
    return h("li", {},
      h("div", { class: "row wrap" }, open,
        hit.authors.length ? h("span", { class: "hint" }, hit.authors.join(", ")) : null,
        where ? h("span", { class: "badge" }, where) : null,
        hit.cites ? h("span", { class: "badge ok" }, hit.cites) : null,
        hit.online ? null : h("span", { class: "badge warn", title: "Its library folder's drive is not connected" }, "offline")),
      h("p", {}, markSegments(hit.snippet).map((s) => (s.mark ? h("mark", {}, s.text) : s.text))));
  });
}

export function summary(r: QueryResult, offset: number): string {
  const n = r.hits.length;
  if (n === 0 && offset === 0) return ""; // the caller shows an empty state
  // "50+" says there are more, as the headings under All do.
  const shown = offset === 0 && !r.more ? `${n} ${n === 1 ? "match" : "matches"}` : `${offset + 1}–${offset + n} of ${offset + n}${r.more ? "+" : ""}`;
  return r.incomplete.length ? `${shown}. Some library folders are still being indexed, so results may be missing.` : shown;
}

// pager shows Previous and Next for a paged search.
export function pager(offset: number, more: boolean, go: (offset: number) => void) {
  const prev = h("button", { type: "button", disabled: offset === 0 }, "Previous");
  const next = h("button", { type: "button", disabled: !more }, "Next");
  prev.addEventListener("click", () => go(Math.max(0, offset - PAGE)));
  next.addEventListener("click", () => go(offset + PAGE));
  return h("div", { class: "row" }, prev, next);
}

