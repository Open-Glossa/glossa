// Which narration clip reads the element that was clicked.

export interface Clip {
  id: string; // element id in the section's HTML
  audio: string;
  begin: number;
  end?: number;
}

// clipFor is the index of the clip for target or its nearest narrated ancestor inside root, or -1.
export function clipFor(clips: Clip[], target: Element, root: Element): number {
  for (let el: Element | null = target; el && el !== root; el = el.parentElement) {
    const id = el.id;
    if (!id) continue;
    const i = clips.findIndex((c) => c.id === id);
    if (i >= 0) return i;
  }
  return -1;
}
