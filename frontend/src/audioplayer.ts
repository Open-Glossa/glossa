// Recorded audio: a small bar over the page that plays a chapter (audio.* commands) and goes on to the next. It
// stays while you move about the app. Recordings stream from the internet, so the bar asks before the first one.

import { Message, run } from "./api";
import { button, clear, h, select } from "./dom";

interface Settings {
  enabled: boolean;
  readers: { id: string; name: string }[];
  attribution: string;
}

interface Chapter {
  ref: string;
  url: string;
  attribution?: string;
}

// A recording a plugin adds (audio.sources); the built-in Berean Standard Bible has the key "".
interface Source {
  key: string;
  name: string;
  plugin: string;
}

const READER_KEY = "glossa.audio.reader";
const SOURCE_KEY = "glossa.audio.source";

let bar: HTMLElement | null = null;
let player: HTMLAudioElement | null = null;

export function closeAudio() {
  player?.pause();
  player?.removeAttribute("src");
  player = null;
  bar?.remove();
  bar = null;
}

export async function listenTo(ref: string) {
  closeAudio();
  const msg = new Message();
  const body = h("div", { class: "row wrap" });
  const mine = bar = h("div", { class: "audio-bar", role: "region", "aria-label": "Recorded audio" },
    h("div", { class: "audio-main" }, body, msg.el), button("×", closeAudio, { "aria-label": "Close the player" }));
  document.body.append(mine);
  const st = await msg.attempt(() => run<Settings>("audio.settings"));
  if (!st || bar !== mine) return;
  const more = await msg.attempt(() => run<{ sources: Source[]; problems?: string[] }>("audio.sources"));
  if (bar !== mine) return;
  const sources = more?.sources ?? [];
  let enabled = st.enabled;
  let at = ref;
  const saved = localStorage.getItem(SOURCE_KEY) ?? "";
  let source = sources.some((s) => s.key === saved) ? saved : "";
  const title = h("strong", {}, ref);
  const pick = sources.length
    ? select([["", "Berean Standard Bible"], ...sources.map((s): [string, string] => [s.key, `${s.name} (${s.plugin})`])], source,
      { "aria-label": "Recording" })
    : null;
  pick?.addEventListener("change", () => {
    source = pick.value;
    localStorage.setItem(SOURCE_KEY, source);
    show();
  });
  if (more?.problems?.length) msg.info(more.problems.join(" "));
  show();

  // A plugin's recording plays once its plugin is on; the built-in one asks before the first time.
  function show() {
    player?.pause();
    if (source || enabled) return play();
    clear(body,
      h("p", { class: "hint" }, "Recordings of the Berean Standard Bible play from audio.bible.helloao.org, which sees your internet address and the chapter. Nothing else is sent."),
      button("Turn on recordings", async () => {
        const on = await msg.attempt(() => run<Settings>("audio.settings", { enable: true }));
        if (on && bar === mine) {
          enabled = on.enabled;
          show();
        }
      }, { class: "primary" }), pick ?? "");
  }

  function play() {
    const audio = player = h("audio", { controls: true, preload: "none" });
    const reader = select(st!.readers.map((r): [string, string] => [r.id, r.name]), localStorage.getItem(READER_KEY) ?? "souer",
      { "aria-label": "Reader" });
    const credit = h("p", { class: "hint" }, source ? "" : st!.attribution);
    async function load(step: number) {
      const asked = source;
      const c = await msg.attempt(() => run<Chapter>("audio.chapter",
        { ref: at, step, ...(asked ? { source: asked } : { reader: reader.value }) }));
      // The bar was closed, or another recording was picked while this one was on its way.
      if (!c || bar !== mine || player !== audio) return;
      // At the end of the Bible there is no next chapter to go on to.
      if (step !== 0 && c.ref === at) return;
      at = c.ref;
      title.textContent = c.ref;
      if (asked) credit.textContent = c.attribution ?? "";
      audio.src = c.url;
      msg.clear();
      // A player that may not start by itself waits for its play button.
      void audio.play().catch(() => {});
    }
    audio.addEventListener("ended", () => void load(1));
    audio.addEventListener("error", () => msg.info("The recording could not be played. Check the internet connection."));
    reader.addEventListener("change", () => {
      localStorage.setItem(READER_KEY, reader.value);
      void load(0);
    });
    clear(body, title,
      button("‹", () => void load(-1), { "aria-label": "Previous chapter" }), audio,
      button("›", () => void load(1), { "aria-label": "Next chapter" }), source ? "" : reader, pick ?? "", credit);
    void load(0);
  }
}
