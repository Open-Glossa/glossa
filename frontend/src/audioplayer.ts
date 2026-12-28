// The Bible audio player: a small bar over the page that plays a chapter and goes on to the next. It stays while you
// move about the app. The recordings come from plugins (audio.* commands); with none on, Glossa offers no listening.

import { Message, run, runQuiet } from "./api";
import { button, clear, h, select } from "./dom";

interface Chapter {
  ref: string;
  url: string;
  attribution?: string;
}

interface Source {
  key: string;
  name: string;
}

const SOURCE_KEY = "glossa.audio.source";

let bar: HTMLElement | null = null;
let player: HTMLAudioElement | null = null;
let available = false;

// audioAvailable says whether a plugin that adds recordings is on, as of the last refreshAudio.
export const audioAvailable = (): boolean => available;

export async function refreshAudio(): Promise<void> {
  available = await runQuiet<{ on: boolean }>("audio.available").then((a) => a.on, () => false);
  if (!available) closeAudio();
}

export function closeAudio() {
  player?.pause();
  player?.removeAttribute("src");
  player = null;
  bar?.remove();
  bar = null;
}

export async function listenTo(ref: string) {
  closeAudio();
  document.dispatchEvent(new Event("glossa:sound"));
  const msg = new Message();
  const body = h("div", { class: "row wrap" });
  const mine = bar = h("div", { class: "audio-bar", role: "region", "aria-label": "Recorded audio" },
    h("div", { class: "audio-main" }, body, msg.el), button("×", closeAudio, { "aria-label": "Close the player" }));
  document.body.append(mine);
  const list = await msg.attempt(() => run<{ sources: Source[]; problems?: string[] }>("audio.sources"));
  if (!list || bar !== mine) return;
  if (list.problems?.length) msg.info(list.problems.join(" "));
  if (!list.sources.length) {
    clear(body, h("p", { class: "hint" }, "There are no recordings to play."));
    return;
  }
  const saved = localStorage.getItem(SOURCE_KEY);
  const pick = select(list.sources.map((s): [string, string] => [s.key, s.name]),
    list.sources.find((s) => s.key === saved)?.key ?? list.sources[0].key, { "aria-label": "Recording" });
  const audio = player = h("audio", { controls: true, preload: "none" });
  const title = h("strong", {}, ref);
  const credit = h("p", { class: "hint" });
  let at = ref;
  async function load(step: number) {
    const source = pick.value;
    const c = await msg.attempt(() => run<Chapter>("audio.chapter", { ref: at, step, source }));
    // The bar was closed, or another recording was picked while this one was on its way.
    if (!c || bar !== mine || pick.value !== source) return;
    // At the end of the Bible there is no next chapter to go on to.
    if (step !== 0 && c.ref === at) return;
    at = c.ref;
    title.textContent = c.ref;
    credit.textContent = c.attribution ?? "";
    audio.src = c.url;
    msg.clear();
    // A player that may not start by itself waits for its play button.
    void audio.play().catch(() => {});
  }
  audio.addEventListener("ended", () => void load(1));
  audio.addEventListener("error", () => msg.info("The recording could not be played. Check the internet connection."));
  pick.addEventListener("change", () => {
    localStorage.setItem(SOURCE_KEY, pick.value);
    audio.pause();
    audio.removeAttribute("src");
    credit.textContent = "";
    void load(0);
  });
  clear(body, title,
    button("‹", () => void load(-1), { "aria-label": "Previous chapter" }), audio,
    button("›", () => void load(1), { "aria-label": "Next chapter" }), pick, credit);
  void load(0);
}
