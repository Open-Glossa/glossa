// Two fingers on a page resize it, as in other apps: Bible and book text steps through the reading sizes, and a PDF's
// pages are drawn larger or smaller. One finger swiped across a Bible turns the chapter (document/bible.ts).

import { bookZoom, setBookZoom } from "./booklayout";
import { TEXT_SIZES } from "./shellwords";
import { prefs, setPrefs } from "./state";

// nearestSize is the reading size closest to a percentage.
export function nearestSize(want: number): number {
  return TEXT_SIZES.reduce((a, b) => (Math.abs(b - want) < Math.abs(a - want) ? b : a));
}

export interface Point { x: number; y: number; t: number }

const EDGE = 32; // Android's own Back gesture starts this close to a side
const FAR = 70;
const SLOW_MS = 600;

// swipeOf says which way a finger's path turns a page: not at all when it starts at an edge, is short, slow (a long press,
// or dragging a selection) or more up and down than across.
export function swipeOf(from: Point, to: Point, width: number): "prev" | "next" | null {
  const dx = to.x - from.x;
  if (from.x < EDGE || from.x > width - EDGE || to.t - from.t > SLOW_MS) return null;
  if (Math.abs(dx) < FAR || Math.abs(dx) < 2 * Math.abs(to.y - from.y)) return null;
  return dx < 0 ? "next" : "prev";
}

export function onSwipe(el: HTMLElement, turn: (dir: "prev" | "next") => void): void {
  let from: Point | null = null;
  const at = (t: Touch): Point => ({ x: t.clientX, y: t.clientY, t: performance.now() });
  const selecting = () => !(document.getSelection()?.isCollapsed ?? true);
  el.addEventListener("touchstart", (e) => { from = e.touches.length === 1 && !selecting() ? at(e.touches[0]) : null; }, { passive: true });
  el.addEventListener("touchcancel", () => { from = null; });
  el.addEventListener("touchend", (e) => {
    const dir = from && !selecting() ? swipeOf(from, at(e.changedTouches[0]), window.innerWidth) : null;
    from = null;
    if (dir) turn(dir);
  });
}

const apart = (t: TouchList) => Math.hypot(t[0].clientX - t[1].clientX, t[0].clientY - t[1].clientY);

export function watchPinch(root: Document): void {
  let start = 0, apply: ((scale: number) => void) | null = null;
  root.addEventListener("touchstart", (e) => {
    apply = null;
    if (e.touches.length !== 2) return;
    const on = e.target as Element;
    if (on.closest(".pdf-box:not(.ink-writing)")) {
      const was = bookZoom();
      apply = (s) => {
        const zoom = Math.round(was * s * 10) / 10;
        if (zoom !== bookZoom()) setBookZoom(zoom);
      };
    } else if (on.closest(".doc-bible, .doc-book, .doc-commentary")) {
      const was = prefs.reading.size;
      apply = (s) => {
        const size = nearestSize(was * s);
        if (size !== prefs.reading.size) setPrefs({ reading: { ...prefs.reading, size } });
      };
    }
    start = apart(e.touches);
  }, { passive: true });
  root.addEventListener("touchmove", (e) => {
    if (!apply || e.touches.length !== 2 || !start) return;
    e.preventDefault();
    apply(apart(e.touches) / start);
  }, { passive: false });
  root.addEventListener("touchend", (e) => { if (e.touches.length < 2) apply = null; }, { passive: true });
}
