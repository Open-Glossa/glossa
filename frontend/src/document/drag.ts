// What is being dragged into or within the study grid. HTML5 drag and drop only shows a drag's data
// on drop, so it is kept here too, for the dashed preview while dragging.

import type { TabSpec } from "./grid";

export const DRAG_TYPE = "application/x-glossa-tab";

export let dragging: { tabId?: string; spec?: TabSpec } | null = null;

export function setDragging(d: typeof dragging): void {
  dragging = d;
}

// draggableSpec makes an element outside the grid (a Library row, a Related card) drag a new tab in.
export function draggableSpec(el: HTMLElement, spec: () => TabSpec | null): void {
  el.draggable = true;
  el.classList.add("drags-tab");
  el.addEventListener("dragstart", (e) => {
    const s = spec();
    if (!s || !e.dataTransfer) return;
    e.stopPropagation();
    dragging = { spec: s };
    e.dataTransfer.setData(DRAG_TYPE, JSON.stringify(s));
    e.dataTransfer.setData("text/plain", s.title ?? "");
    e.dataTransfer.effectAllowed = "copyMove";
  });
  el.addEventListener("dragend", () => { dragging = null; });
}

// insertIndex is where in a row of tabs a drop at x goes: before the first tab whose middle is right of x.
export function insertIndex(tabs: { left: number; right: number }[], x: number): number {
  const i = tabs.findIndex((r) => x < (r.left + r.right) / 2);
  return i < 0 ? tabs.length : i;
}

// markInsert draws the line that shows where a dragged tab will go (style.css); index null takes it away.
export function markInsert(tabs: Element[], index: number | null): void {
  tabs.forEach((t, i) => {
    t.classList.toggle("drop-before", i === index);
    t.classList.toggle("drop-after", index === tabs.length && i === tabs.length - 1);
  });
}

// scrollNearEdge moves a row of tabs that is wider than its place while a drag is held near one of its ends.
export function scrollNearEdge(strip: HTMLElement, x: number): void {
  const r = strip.getBoundingClientRect();
  if (x < r.left + 28) strip.scrollLeft -= 12;
  else if (x > r.right - 28) strip.scrollLeft += 12;
}
