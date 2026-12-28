// A narrated EPUB's recording, played with the text it reads marked (EPUB Media Overlays). The core gives each
// chapter's timings (book.narration) and the recording's bytes (book.narration_audio). A book that is narrated gets
// a small bar above its text; clicking a sentence while the bar is in use reads from there.

import { run } from "../api";
import { closeAudio } from "../audioplayer";
import { base64ToBytes, concatBytes } from "../bookhelpers";
import { button, h, select } from "../dom";
import { Clip, clipFor } from "../narrationclips";
import { stopReading } from "../readaloud";
import type { BookCtx } from "./bookctx";
import { show } from "./bookpaging";
import { secEl } from "./bookpos";

const RATE_KEY = "glossa.narration.rate";

export function wireNarration(c: BookCtx): { destroy(): void } {
  const audio = new Audio();
  let itemId = ""; // the book the bar is for
  let section = 0; // the section whose clips are loaded
  let clips: Clip[] = [];
  let at = -1;
  let file = ""; // the recording in the player
  let url = "";
  let lit: Element | null = null;
  let timer = 0;
  let ticket = 0; // a newer start, or closing, drops what an older one was still fetching

  const play = button("▶ Listen", () => (audio.paused ? void resume() : pause()), { title: "Play this book's narration" });
  const prev = button("‹", () => void start(at - 1), { "aria-label": "Previous sentence" });
  const next = button("›", () => void start(at + 1), { "aria-label": "Next sentence" });
  const rate = select([["0.8", "0.8×"], ["1", "1×"], ["1.25", "1.25×"], ["1.5", "1.5×"], ["2", "2×"]],
    localStorage.getItem(RATE_KEY) || "1", { "aria-label": "Narration speed" });
  rate.addEventListener("change", () => { localStorage.setItem(RATE_KEY, rate.value); audio.playbackRate = Number(rate.value); });
  const bar = h("div", { class: "narration-bar", role: "group", "aria-label": "Narration", hidden: true }, play, prev, next, rate);
  c.reader.insertBefore(bar, c.body);

  function mark(el: Element | null) {
    lit?.classList.remove("narrating");
    lit = el;
    el?.classList.add("narrating");
  }
  function state() {
    play.textContent = audio.paused ? "▶ Listen" : "❚❚ Pause";
    prev.disabled = next.disabled = at < 0;
    clearInterval(timer);
    // timeupdate comes only a few times a second, too coarse to move between sentences.
    if (!audio.paused) timer = window.setInterval(tick, 60);
  }
  function pause() {
    audio.pause();
    state();
  }
  function reset() {
    ticket++;
    pause();
    mark(null);
    clips = [];
    section = 0;
    at = -1;
    file = "";
    audio.removeAttribute("src");
    if (url) URL.revokeObjectURL(url);
    url = "";
    state();
  }

  const elementFor = (clip: Clip) => secEl(c, section)?.querySelector(`[id="${CSS.escape(clip.id)}"]`) ?? null;

  function follow(el: Element) {
    const box = c.body.getBoundingClientRect();
    const r = el.getBoundingClientRect();
    if (r.top < box.top + 4 || r.bottom > box.bottom - 4) c.body.scrollTop += r.top - box.top - box.height / 4;
  }

  async function load(n: number): Promise<boolean> {
    const b = c.book;
    if (!b) return false;
    if (section === n) return clips.length > 0;
    const r = await c.msg.attempt(() => run<{ clips: Clip[] }>("book.narration", { item_id: b.item_id, file_id: b.file_id, section: n }));
    if (!r || c.book !== b) return false;
    section = n;
    clips = r.clips;
    at = -1;
    return clips.length > 0;
  }

  async function fetchRecording(path: string): Promise<boolean> {
    if (file === path) return true;
    const b = c.book!;
    const mine = ticket;
    const parts: Uint8Array[] = [];
    let offset = 0;
    let type = "";
    for (;;) {
      const chunk = await c.msg.attempt(() => run<{ data: string; eof: boolean; type: string }>("book.narration_audio",
        { item_id: b.item_id, file_id: b.file_id, path, offset }));
      if (!chunk || mine !== ticket) return false;
      const bytes = base64ToBytes(chunk.data);
      parts.push(bytes);
      offset += bytes.length;
      type = chunk.type;
      if (chunk.eof || bytes.length === 0) break;
    }
    if (url) URL.revokeObjectURL(url);
    url = URL.createObjectURL(new Blob([concatBytes(parts) as BlobPart], { type }));
    audio.src = url;
    file = path;
    await new Promise<void>((done) => {
      audio.addEventListener("loadedmetadata", () => done(), { once: true });
      audio.addEventListener("error", () => done(), { once: true });
    });
    return mine === ticket;
  }

  // start reads from clip i of the loaded section; seek is false when the recording is already there.
  async function start(i: number, seek = true) {
    if (i < 0 || i >= clips.length) return;
    const clip = clips[i];
    const mine = ++ticket;
    const other = file !== clip.audio;
    at = i;
    if (!(await fetchRecording(clip.audio)) || mine !== ticket) return;
    if (seek || other) audio.currentTime = clip.begin;
    audio.playbackRate = Number(rate.value);
    const el = elementFor(clip);
    mark(el);
    if (el) follow(el);
    if (audio.paused) {
      stopReading();
      closeAudio();
      await audio.play().catch(() => c.msg.info("The narration could not be played."));
    }
    state();
  }

  function tick() {
    const clip = clips[at];
    if (!clip || audio.paused || file !== clip.audio) return;
    if (!secEl(c, section)) return void reset(); // the pages were turned away from under it
    if (clip.end && audio.currentTime >= clip.end) void advance();
  }

  async function advance() {
    const now = clips[at];
    const then = clips[at + 1];
    if (then) {
      // The usual case: the next sentence follows on in the same recording, which just keeps playing.
      const joined = now && then.audio === now.audio && Math.abs(then.begin - (now.end ?? -1)) < 0.3;
      return start(at + 1, !joined);
    }
    audio.pause();
    const b = c.book;
    for (let n = section + 1; b && c.book === b && n <= b.sections; n++) {
      const mine = ++ticket;
      if (!(await load(n))) continue;
      if (!secEl(c, n)) await show(c, n, {});
      if (mine === ticket) await start(0);
      return;
    }
    reset();
  }
  audio.addEventListener("ended", () => void advance());
  // One voice at a time: Read aloud or the Bible's recordings starting pauses this.
  const hush = () => { if (!audio.paused) pause(); };
  document.addEventListener("glossa:sound", hush);

  // Play: on from where it paused, or else from the first narrated sentence in view.
  async function resume() {
    if (at >= 0 && secEl(c, section) && lit?.isConnected) {
      stopReading();
      closeAudio();
      await audio.play().catch(() => {});
      return state();
    }
    reset();
    let n = c.section;
    const b = c.book;
    while (b && n <= b.sections && !(await load(n))) n++;
    if (!b || c.book !== b || !clips.length) return c.msg.info("There is no narration from here on.");
    if (!secEl(c, n)) await show(c, n, {});
    const top = c.body.getBoundingClientRect().top;
    const first = clips.findIndex((clip) => (elementFor(clip)?.getBoundingClientRect().bottom ?? -Infinity) > top + 4);
    await start(Math.max(0, first));
  }

  c.text.addEventListener("click", (e) => {
    if (at < 0 || !window.getSelection()?.isCollapsed || (e.target as Element).closest("a")) return;
    const sec = (e.target as Element).closest<HTMLElement>(".book-sec");
    if (!sec) return;
    void (async () => {
      const n = Number(sec.dataset.sec);
      if (n !== section) { mark(null); if (!(await load(n))) return; }
      const i = clipFor(clips, e.target as Element, sec);
      if (i >= 0) await start(i);
    })();
  });

  // The bar shows when the pane holds a narrated book; another book stops the last one's narration.
  const watch = new MutationObserver(() => {
    const id = c.book?.item_id ?? "";
    if (id !== itemId) { reset(); itemId = id; }
    bar.hidden = !c.book?.narrated;
  });
  watch.observe(c.body, { childList: true, subtree: true });
  state();

  return {
    destroy() {
      watch.disconnect();
      document.removeEventListener("glossa:sound", hush);
      reset();
    },
  };
}
