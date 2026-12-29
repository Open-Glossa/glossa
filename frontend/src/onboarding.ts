// What a new user sees: a screen to pick one or more first Bibles, one reading tip, and a short "Getting started" list at the top of
// the Menu. People who already had a Bible when they first opened this version see none of it.

import { run } from "./api";
import { ask } from "./ask";
import { biblesChanged, installedBibles, onBibles } from "./bibles";
import { button, clear, h } from "./dom";
import { downloadEach } from "./firstbibles";
import { addGreekHebrew, canTagKJV } from "./wordhelp";
import { inWebApp } from "./phone";
import { closePopover, refitPopover } from "./popover";
import { loadPref, savePref } from "./state";

// The three offered first, all free and public domain: [catalogue, item, name]. The King James is eBible.org's copy, which
// has Strong's numbers; the Berean gets its Greek and Hebrew after it arrives (wordhelp.ts).
const CHOICES: [string, string, string][] = [["helloao", "BSB", "Berean Standard"], ["ebible", "eng-kjv2006", "King James"], ["helloao", "ENGWEBP", "World English"]];
// Where eBible.org cannot be read (the web version), the King James is the Free Use Bible API's, without the numbers.
const PLAIN_KJV: [string, string, string] = ["helloao", "eng_kjv", "King James"];
const choice = (item: string) => [...CHOICES, PLAIN_KJV].find(([, id]) => id === item)!;

interface Start {
  new?: boolean; // saw the first screen, so gets the tip and the list
  skipped?: boolean; // chose See all
  tip?: boolean; // the tip was closed
  hidden?: boolean; // the list was hidden or finished
}

const WEB_SAVED = "Your notes and Bibles are saved only in this browser, on this device. They do not sync. Clearing this site's data in your browser's settings deletes them. To keep a copy of your notes, use Settings, Your library, Export.";

const KEY = "glossa.start";
const start = () => loadPref<Start>(KEY, {});
const keep = (patch: Start) => savePref(KEY, { ...start(), ...patch });

let view = "reader";
let shell: HTMLElement | null = null;
let tip: HTMLElement | null = null;
let notice: HTMLElement | null = null; // Bibles still downloading, or not downloaded, after the first screen closed

// startOnboarding shows the first screen when no Bible is installed.
export function startOnboarding(root: HTMLElement): void {
  shell = root;
  onBibles(() => void showTip());
  document.addEventListener("glossa:marks-changed", closeTip);
  document.addEventListener("selectionchange", () => {
    if (tip && !tip.hidden && !document.getSelection()?.isCollapsed) closeTip();
  });
  void (async () => {
    // Asked directly: a failed call must not look like an empty library.
    const bibles = await run<unknown[]>("bible.modules").catch(() => null);
    if (bibles && bibles.length === 0 && !start().skipped) firstScreen(root);
    else void showTip();
  })();
}

export function onboardingView(id: string): void {
  view = id;
  if (tip) tip.hidden = id !== "reader";
  else void showTip();
}

async function showTip(): Promise<void> {
  const s = start();
  if (!shell || tip || notice || !s.new || s.tip || view !== "reader" || shell.querySelector(".first-run")) return;
  if ((await installedBibles()).length === 0 || tip || notice) return;
  tip = h("div", { class: "start-tip highlight-tip", role: "status" }, h("span", {}, "Select words to highlight them."), button("Got it", closeTip));
  tip.hidden = view !== "reader";
  shell.append(tip);
}

function closeTip(): void {
  if (!tip) return;
  tip.remove();
  tip = null;
  keep({ tip: true });
}

function firstScreen(root: HTMLElement): void {
  keep({ new: true });
  const status = h("p", { class: "first-status", role: "status" });
  const boxes = CHOICES.map(([, id, name], i) => h("label", { class: "first-choice" },
    h("input", { type: "checkbox", name: "first-bible", value: id, ...(i === 0 ? { checked: true } : {}), onchange: () => count() }), h("span", {}, name)));
  const get = button("Download", () => void download(), { class: "primary" });
  const picked = () => [...el.querySelectorAll<HTMLInputElement>("input:checked")].map((c) => c.value);
  function count() {
    const n = picked().length;
    get.textContent = n > 1 ? `Download ${n} Bibles` : "Download";
    get.disabled = n === 0;
  }
  const all = button("See all", () => {
    keep({ skipped: true });
    close();
    location.hash = "#bibles";
  }, { class: "link" });
  const el = h("section", { class: "first-run", "aria-label": "Pick a Bible" }, h("div", { class: "first-column" },
    h("h1", {}, "Pick a Bible"),
    h("p", { class: "hint" }, "You can pick more than one."),
    h("fieldset", {}, h("legend", { class: "sr-only" }, "Bibles"), boxes),
    inWebApp() ? null : h("p", { class: "hint" }, "Free. Download turns on Bible catalogues and gets the text from bible.helloao.org or eBible.org. Berean and King James also get their Greek and Hebrew, with dictionaries from STEPBible on GitHub. Nothing about you is sent."),
    status, get, all));
  const behind = [...root.children] as HTMLElement[];
  for (const c of behind) c.inert = true;
  root.append(el);
  // A Bible that arrives another way (a file, another window) ends the first screen too.
  const stop = onBibles((list) => { if (list.length) close(); });

  function close() {
    if (!el.isConnected) return;
    stop();
    el.remove();
    for (const c of behind) c.inert = false;
    void showTip();
  }

  // The first Bible to arrive opens the reader; any others carry on, told about in a line at the bottom.
  async function download() {
    // The web version keeps everything in the browser, so it says so before the first download.
    if (inWebApp() && !(await ask("Before you download", WEB_SAVED, "Proceed", false))) return;
    let items = picked();
    const locked = [get, all, ...el.querySelectorAll("input")];
    for (const c of locked) c.disabled = true;
    clear(status, "Connecting…");
    if (!(await canTagKJV().catch(() => true))) items = items.map((i) => (i === "eng-kjv2006" ? PLAIN_KJV[1] : i));
    const failed = await fetchBibles(items, status);
    if (!failed.length || failed.length < items.length) return;
    clear(status, "That did not work. Check your internet connection and try again.");
    for (const c of locked) c.disabled = false;
    count();
  }

  // Downloads the Bibles one at a time, reporting on the first screen while it is up and in the notice after it.
  async function fetchBibles(items: string[], first: HTMLElement | null): Promise<string[]> {
    const nameOf = (item: string) => choice(item)[2];
    const got: { item: string; id: string }[] = [];
    const refreshed = new Set<string>();
    let current = items[0];
    const say = (text: string) => {
      if (first?.isConnected) clear(first, text);
      else showNotice(text);
    };
    const poll = window.setInterval(async () => {
      const item = current;
      const ps = await run<{ source: string; item: string; phase: string; done: number; total: number }[]>("bible.progress").catch(() => []);
      const p = ps.find((x) => x.source === choice(item)[0] && x.item === item);
      if (!p || item !== current) return;
      const of = items.length > 1 ? ` ${nameOf(item)}` : "";
      say(p.phase !== "downloading" ? `Installing${of}…` : p.total > 0 ? `Downloading${of} ${Math.min(100, Math.round((100 * p.done) / p.total))}%` : `Downloading${of}…`);
    }, 400);
    try {
      const failed = await downloadEach(items, async () => {
        await run("bible.sources", { enable: true });
      }, async (item) => {
        current = item;
        if (!first?.isConnected) showNotice(`Downloading ${nameOf(item)}…`);
        const source = choice(item)[0];
        if (!refreshed.has(source)) {
          await run("bible.sources", { refresh: true, source });
          refreshed.add(source);
        }
        const res = await run<{ module?: { id: string } }>("bible.get", { source, item, accept_licence: true });
        if (res?.module) got.push({ item, id: res.module.id });
        await biblesChanged();
        close();
      });
      if (got.some((g) => g.item !== "ENGWEBP")) void greek(got.map((g) => g.id), failed);
      else if (!el.isConnected) finish(failed);
      return failed;
    } finally {
      clearInterval(poll);
      current = "";
    }
  }

  // The Greek and Hebrew follow the text, which can be read meanwhile.
  async function greek(ids: string[], missing: string[]) {
    try {
      const mods = (await installedBibles()).filter((m) => ids.includes(m.id));
      await addGreekHebrew(mods, (text) => showNotice(text));
      finish(missing);
    } catch (e) {
      console.error("Greek and Hebrew:", e);
      showNotice("The Greek and Hebrew did not download.",
        button("Try again", () => { showNotice("Connecting…"); void greek(ids, missing); }),
        button("Close", () => finish(missing)));
    }
  }

  // Once the screen is gone: name what did not arrive and offer it again, or take the notice away.
  function finish(missing: string[]) {
    if (!missing.length) return hideNotice();
    const names = missing.map((item) => choice(item)[2]).join(" and ");
    showNotice(`${names} did not download.`,
      button("Try again", () => { showNotice("Connecting…"); void fetchBibles(missing, null); }),
      button("Close", hideNotice));
  }
}

function showNotice(text: string, ...actions: HTMLElement[]): void {
  if (!notice) {
    tip?.remove(); // one line at a time; the tip comes back afterwards
    tip = null;
    notice = h("div", { class: "start-tip", role: "status" });
    shell!.append(notice);
  }
  clear(notice, h("span", {}, text), ...actions);
}

function hideNotice(): void {
  notice?.remove();
  notice = null;
  void showTip();
}

const STEPS: { name: string; to: string; done: () => Promise<boolean> }[] = [
  { name: "Get a Bible", to: "#bibles", done: async () => (await installedBibles()).length > 0 },
  { name: "Highlight a verse", to: "#reader", done: async () => (await run<unknown[]>("highlight.list", { limit: 1 })).length > 0 },
  { name: "Write a note", to: "#notes", done: async () => (await run<unknown[]>("note.list", { limit: 1 })).length > 0 },
  { name: "Bring your books", to: "#library", done: async () => (await run<{ total: number }>("library.items", { limit: 1 })).total > 0 },
];

let lastDone: boolean[] = [true, false, false, false];

// startList is the Getting started line for the top of a menu, or null. It opens into the list, so that until then it
// takes one row. It draws from what was last known and then counts again.
export function startList(): HTMLElement | null {
  const s = start();
  if (!s.new || s.hidden) return null;
  const count = h("span", {});
  const toggle = button("", (e) => {
    e.stopPropagation(); // the menu stays open
    body.hidden = !body.hidden;
    toggle.setAttribute("aria-expanded", String(!body.hidden));
    refitPopover();
  }, { class: "start-toggle", "aria-expanded": "false" });
  toggle.append(h("strong", {}, "Getting started"), count);
  const rows = STEPS.map((step) => {
    const b = button("", () => { closePopover(); location.hash = step.to; }, { class: "start-step" });
    b.append(h("span", {}, step.name));
    return b;
  });
  const body = h("div", { class: "start-steps", hidden: true }, rows, button("Hide", () => { keep({ hidden: true }); el.remove(); }, { class: "link" }));
  const el = h("div", { class: "start-list", role: "group", "aria-label": "Getting started" }, toggle, body);
  const draw = () => {
    rows.forEach((r, i) => {
      r.classList.toggle("done", lastDone[i]);
      r.setAttribute("aria-label", `${STEPS[i].name}${lastDone[i] ? ", done" : ""}`);
    });
    count.textContent = `${lastDone.filter(Boolean).length} of ${STEPS.length}`;
  };
  draw();
  void Promise.all(STEPS.map((step, i) => step.done().catch(() => lastDone[i]))).then((done) => {
    lastDone = done;
    draw();
    if (done.every(Boolean)) keep({ hidden: true }); // shown complete this once
  });
  return el;
}
