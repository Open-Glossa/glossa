// The New tab page: what Ctrl+T opens. The passage last read, then the other four things the pane's + menu
// offers (newtabwords.ts). Choosing one turns this tab into that (host.replace), so no further tab opens.

import { run, type Ref } from "../api";
import { installedBibles } from "../bibles";
import { h } from "../dom";
import type { Column } from "../helpers";
import { icon } from "../icons";
import { state } from "../state";
import { NEW_TAB_ITEMS, stepLink, type NewTabItem } from "./newtabwords";
import type { DocHost, DocView } from "./view";

export function newTabDoc(host: DocHost): DocView {
  const links = NEW_TAB_ITEMS.map((it) =>
    h("button", { type: "button", class: it.id === "bible" ? "newtab-link newtab-hero" : "newtab-link", "data-item": it.id, onclick: () => host.replace(it.spec) },
      icon(it.icon), h("span", { class: "newtab-label" }, it.label)));
  const [bible, ...rest] = links;
  const el = h("div", { class: "doc doc-newtab" }, h("nav", { class: "newtab-page", "aria-label": "New tab" },
    bible, h("div", { class: "newtab-list" }, rest)));
  void lastRead(bible, NEW_TAB_ITEMS[0], host.ref() || state.ref);
  el.addEventListener("keydown", (e) => {
    if (e.key === "Escape" || ((e.ctrlKey || e.metaKey) && !e.altKey && !e.shiftKey && e.key.toLowerCase() === "w")) {
      e.preventDefault();
      e.stopPropagation(); // Ctrl+W closes this tab, not its pane
      host.close();
      return;
    }
    if (e.ctrlKey || e.metaKey || e.altKey) return;
    const at = links.indexOf(document.activeElement as HTMLButtonElement);
    const to = stepLink(e.key, at < 0 ? 0 : at, links.length);
    if (to === null) return;
    e.preventDefault();
    links[to]?.focus();
  });
  return { el, focus: () => links[0]?.focus(), destroy() {} };
}

// lastRead fills the Bible button with the passage it opens at and how it begins. Without a Bible or a
// passage it stays a plain button.
async function lastRead(button: HTMLElement, item: NewTabItem, ref: string): Promise<void> {
  const installed = await installedBibles().catch(() => []);
  const module = state.modules.find((id) => installed.some((m) => m.id === id)) ?? installed[0]?.id;
  if (!module || !ref) return;
  const p = await run<Ref>("verse.parse", { ref }).catch(() => null);
  const r = p && await run<{ columns: Column[] }>("bible.parallel", { modules: [module], ref: p.osis }).catch(() => null);
  const verses = r?.columns[0]?.verses ?? [];
  if (!p || !verses.length) return;
  const name = installed.find((m) => m.id === module)?.abbreviation || module;
  button.replaceChildren(
    h("span", { class: "newtab-where" }, h("span", { class: "newtab-label" }, `${item.label} · ${name}`), icon(item.icon)),
    h("span", { class: "newtab-passage" }, p.display),
    h("span", { class: "newtab-text" }, verses.slice(0, 4).map((v) => v.text).join(" ")));
}
