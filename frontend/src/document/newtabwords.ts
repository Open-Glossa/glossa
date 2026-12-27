// The five things a new tab offers. The pane's + menu and the New tab page read this one list, so the two
// cannot drift apart. Pure data, no DOM (newtabwords.test.ts).

import type { TabSpec } from "./grid";

export interface NewTabItem {
  id: string;
  label: string;
  icon: string; // a name in icons.ts
  spec: TabSpec; // the tab this item opens (the menu adds it as a tab, the page turns its own tab into it)
}

export const NEW_TAB_ITEMS: NewTabItem[] = [
  { id: "bible", label: "Bible", icon: "reader", spec: { kind: "bible" } },
  { id: "library", label: "Library", icon: "library", spec: { kind: "library" } },
  { id: "search", label: "Search", icon: "search", spec: { kind: "search" } },
  { id: "work", label: "Documents", icon: "work", spec: { kind: "work" } },
  { id: "note", label: "New note", icon: "notes", spec: { kind: "note" } },
];

// stepLink gives the index of the link an arrow key moves to from index i among n links: Down and Right go on, Up and Left go
// back, Home and End go to the ends, and it stops at the ends. null means the key is not one that moves.
export function stepLink(key: string, i: number, n: number): number | null {
  if (n <= 0) return null;
  switch (key) {
    case "ArrowDown": case "ArrowRight": return Math.min(n - 1, i + 1);
    case "ArrowUp": case "ArrowLeft": return Math.max(0, i - 1);
    case "Home": return 0;
    case "End": return n - 1;
    default: return null;
  }
}
