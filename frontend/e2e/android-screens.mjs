// Temporary: pictures of every phone screen from the installed app on an emulator (.github/workflows/screens.yml).
import { execFileSync } from "node:child_process";
import { mkdirSync, writeFileSync, appendFileSync } from "node:fs";
import { drive, sleep, within } from "./phone-driver.mjs";

const APP = "io.github.perlsowisdom.glossa";
const OUT = "build/screens";
mkdirSync(OUT, { recursive: true });
const adb = (...a) => execFileSync("adb", a, { encoding: "utf8", maxBuffer: 64 << 20, timeout: 60000 });
const note = (s) => { console.log(s); appendFileSync(`${OUT}/log.txt`, s + "\n"); };

let view = null;
async function onScreen(page, { x, y }) {
  if (!view) {
    let node;
    for (let i = 0; !node; i++, await sleep(2000)) {
      try {
        adb("shell", "uiautomator", "dump", "/sdcard/window.xml");
        node = adb("shell", "cat", "/sdcard/window.xml").match(/<node [^>]*class="android\.webkit\.WebView"[^>]*>/)?.[0];
      } catch (e) { if (i > 4) throw e; }
      if (i > 8) throw new Error("no web view in the window dump");
    }
    const [x1, y1, x2] = /bounds="\[(\d+),(\d+)\]\[(\d+),(\d+)\]"/.exec(node).slice(1).map(Number);
    view = { x: x1, y: y1, scale: (x2 - x1) / (await page.ev(() => innerWidth)) };
    note(`web view at ${x1},${y1}, scale ${view.scale}, ${await page.ev(() => innerWidth + "x" + innerHeight)}`);
  }
  return [view.x + x * view.scale, view.y + y * view.scale].map((n) => String(Math.round(n)));
}
const gestures = {
  async tap(page, p) { adb("shell", "input", "tap", ...(await onScreen(page, p))); },
  async longPress(page, p) { const at = await onScreen(page, p); adb("shell", "input", "swipe", ...at, ...at, "900"); },
};

let page;
async function open() {
  view = null;
  adb("shell", "am", "force-stop", APP);
  adb("shell", "am", "start", "-W", "-n", `${APP}/.MainActivity`);
  let socket = "";
  for (let i = 0; i < 60 && !socket; i++, await sleep(500)) {
    try {
      const pid = adb("shell", "pidof", APP).trim();
      if (adb("shell", "cat", "/proc/net/unix").includes(`webview_devtools_remote_${pid}`)) socket = `webview_devtools_remote_${pid}`;
    } catch { /* not started yet */ }
  }
  adb("forward", "tcp:9222", `localabstract:${socket}`);
  let target;
  for (let i = 0; i < 40 && !target; i++, await sleep(500)) target = (await (await fetch("http://127.0.0.1:9222/json", { signal: AbortSignal.timeout(5000) })).json()).find((t) => t.type === "page");
  page = await drive(target.webSocketDebuggerUrl, gestures);
  await page.wait("#app", { timeout: 60000 });
  await sleep(4000);
}

let mode = "";
async function shot(name) {
  await sleep(800);
  note(`${new Date().toISOString().slice(11, 19)} ${mode}-${name}`);
  writeFileSync(`${OUT}/${mode}-${name}.png`, execFileSync("adb", ["exec-out", "screencap", "-p"], { maxBuffer: 64 << 20 }));
  // What runs off the side, so it is not only the eye that has to find it.
  const off = await within(8000, "measuring", page.ev(() => [...document.querySelectorAll("body *")].filter((e) => {
    const r = e.getBoundingClientRect();
    if (!r.width || getComputedStyle(e).visibility === "hidden" || (r.right <= innerWidth + 1 && r.left >= -1)) return false;
    for (let p = e.parentElement; p; p = p.parentElement) if (/(auto|scroll|hidden|clip)/.test(getComputedStyle(p).overflowX) && p !== document.body) return false;
    return true;
  }).slice(0, 4).map((e) => `${e.tagName}.${e.className} "${(e.textContent || "").slice(0, 30)}"`))).catch(() => []);
  if (off.length) note(`${mode}-${name}: off the side: ${off.join(" | ")}`);
}
async function step(name, fn) {
  try {
    await within(30000, name, (async () => { await fn(); await shot(name); })());
  } catch (e) {
    note(`${mode}-${name}: FAILED ${e.message}`);
    await shot(`${name}-failed`).catch(() => {});
    await within(60000, "opening again", open()).catch((x) => note(`reopen: ${x.message}`));
  }
}
// fresh puts the app back on a place with nothing open over it.
async function at(hash) {
  await page.ev(() => { for (let i = 0; i < 4 && window.glossaMobile && (document.querySelector(".popover") || document.body.classList.contains("sidebar-open")); i++) window.glossaMobile.back(); });
  adb("shell", "input", "keyevent", "111"); // Escape puts the keyboard away
  await page.go(hash);
  await sleep(600);
}
const bar = (t) => page.tap(".phone-bar button", { text: t });
const menuRow = async (t) => { await bar("Menu"); await page.tap(".popover button", { text: t }); };
const down = () => page.ev(() => { for (const e of document.querySelectorAll("main, .popover, .tool-panels, main *")) if (e.scrollHeight > e.clientHeight + 20 && /(auto|scroll)/.test(getComputedStyle(e).overflowY)) e.scrollTop += innerHeight * 0.75; });
const back = async (what, gone) => {
  const showing = () => page.ev((s) => [...document.querySelectorAll(s)].some((e) => e.getClientRects().length), gone).catch(() => false);
  if (!(await showing())) { note(`${mode}: back button on ${what}: nothing was open`); return; }
  adb("shell", "input", "keyevent", "4");
  await sleep(900);
  const open = await page.ev((s) => [...document.querySelectorAll(s)].some((e) => e.getClientRects().length), gone);
  note(`${mode}: back button on ${what}: ${open ? "STILL OPEN" : "closed it"}`);
};

const theme = async (dark) => {
  await page.ev((d) => localStorage.setItem("glossa.dark", JSON.stringify(d)), dark);
  await page.ev(() => location.reload());
  await sleep(4000);
};
const night = (on) => adb("shell", "cmd", "uimode", "night", on ? "yes" : "no");

async function data() {
  mode = "setup";
  await page.tap(".first-run button", { text: "^Download$" });
  await page.until("the first Bible", async () => (await page.seen(".first-run")) === null, 240000);
  const tries = [
    ["bible.sources", { refresh: true }],
    ["bible.get", { source: "helloao", item: "eng_kjv", accept_licence: true }],
    ["note.create", { body: "Light comes before the sun is made. This note is long enough to wrap onto a second line.", ref: "John.1.3" }],
    ["document.create", { kind: "sermon" }],
    ["list.create", { name: "Verses about light and the very long name of a list that goes on", kind: "verses" }],
  ];
  for (const [id, p] of tries) await page.run(id, p).catch((e) => note(`${id}: ${e.message}`));
}

const SETTINGS = ["appearance", "writing", "sidebar", "search", "online", "freebooks", "citations", "data", "storage", "sync", "privacy", "model", "plugins", "plugins-browse", "apps", "updates", "commands", "about"];

async function tour() {
  await step("02-reader", () => at("#reader"));
  await step("03-menu-reader", async () => { await at("#reader"); await bar("Menu"); });
  await back("the menu", ".popover");
  await step("04-tabs", async () => { await at("#reader"); await bar("Tabs"); });
  await step("05-new-tab", async () => { await page.tap(".popover button", { text: "New tab" }); });
  // Close the new tab again, or every later "reader" picture is of the new tab page.
  await bar("Tabs").then(() => page.tap(".phone-tab-row:last-of-type .phone-tab-close")).then(() => page.ev(() => window.glossaMobile.back())).catch((e) => note(`close tab: ${e.message}`));
  await step("06-passage-picker", async () => { await at("#reader"); await page.tap(".place-input"); });
  await step("07-passage-keyboard", async () => { await page.tap(".popover input"); });
  await step("08-reading-settings", async () => { await at("#reader"); await menuRow("Reading settings"); });
  await step("09-find-keyboard", async () => { await at("#reader"); await menuRow("Find on this page"); await page.tap(".popover input"); });
  await step("10-tab-more", async () => { await at("#reader"); await menuRow("More for this tab"); });
  await step("11-help", async () => { await at("#reader"); await menuRow("Help"); });
  for (const [n, id] of [["12", "passage"], ["13", "word"], ["14", "compare"], ["15", "chat"]]) {
    await step(`${n}-tools-${id}`, async () => { if (id === "passage") { await at("#reader"); await page.tap(".topbar .phone-study"); } await page.tap(`#tool-tab-${id}`); });
  }
  await back("the study tools", "#rightbar");
  await step("16-search", () => at("#search"));
  await step("17-search-keyboard", async () => { await page.tap("#search-q"); });
  await step("18-search-results", async () => { await page.type("light"); await page.key("Enter"); await sleep(1500); });
  await step("19-library", () => at("#library"));
  await step("20-documents", () => at("#documents"));
  await step("21-new", async () => { await page.tap(".new-btn, .view button.primary", { text: "New" }); });
  await back("the New sheet", ".popover");
  await step("22-notes", () => at("#notes"));
  await step("23-note", async () => { await page.tap(".work-card"); await sleep(1500); });
  await step("24-note-keyboard", async () => { await page.tap(".doc-page .rich-text[contenteditable=true]"); });
  await step("25-note-tools", async () => { adb("shell", "input", "keyevent", "111"); await sleep(600); await page.tap(".page-head .phone-study"); });
  await back("the study tools over a note", "#rightbar");
  await step("26-sermons", () => at("#sermons"));
  await step("27-sermon", async () => { await page.tap(".sermon-table tbody tr"); await sleep(1500); });
  for (const [n, h] of [["28", "highlights"], ["29", "lists"], ["30", "plans"], ["31", "templates"], ["32", "reports"], ["33", "bin"], ["34", "bibles"], ["35", "timeline"]]) await step(`${n}-${h}`, () => at(`#${h}`));
  await step("36-settings", async () => { await at("#reader"); await bar("Menu"); await page.tap(".popover button", { text: "^Settings$", exact: true }); });
  await step("37-menu-settings", async () => { await bar("Menu"); });
  for (const [i, id] of SETTINGS.entries()) {
    await step(`40-set-${String(i).padStart(2, "0")}-${id}`, () => at(`#settings/${id}`));
    const more = await page.ev(() => { const m = document.querySelector("main"); return m.scrollHeight > m.clientHeight + 120; }).catch(() => false);
    if (more) await step(`40-set-${String(i).padStart(2, "0")}-${id}-more`, down);
  }
}

// One emulator takes one look, so the four run side by side.
const [on, dark] = { light: [false, "navy"], navy: [true, "navy"], ink: [true, "ink"], big: [true, "ink"] }[process.env.MODE];
mode = process.env.MODE;
setTimeout(() => { note("out of time"); process.exit(0); }, 28 * 60000);
try {
  if (mode === "big") adb("shell", "settings", "put", "system", "font_scale", "1.3");
  night(on);
  adb("shell", "pm", "clear", APP);
  await open();
  if (dark !== "navy") await theme(dark);
  await step("01-first-start", async () => { await page.wait(".first-run"); });
  await data();
  mode = process.env.MODE;
  await open();
  view = null;
  await tour();
  note("done");
} catch (e) {
  note(`stopped: ${e.stack}`);
  await shot("stopped").catch(() => {});
}
process.exit(0);
