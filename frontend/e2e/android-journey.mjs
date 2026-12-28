// The student's days with the phone app (phone-student.mjs), in the installed app on an emulator with real touches and
// the real catalogues. Run by scripts/check-android.sh. The desktop journey cannot see what only goes wrong on Android,
// such as a folder the app may not write to.
import { execFileSync } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { pdf } from "./fixtures.mjs";
import { commentary } from "./journey-steps.mjs";
import { drive, sleep, within } from "./phone-driver.mjs";
import { steps, student } from "./phone-student.mjs";

const APP = "io.github.perlsowisdom.glossa";
const OUT = "build/android-journey";
const BOOKS = ["romans-commentary.epub", "assurance-lectures.pdf"];
mkdirSync(OUT, { recursive: true });

// The emulator's connection sometimes drops for a few seconds. A command refused for that never reached it, so it
// is sent again once the device is back.
function adb(...args) {
  const run = (...a) => execFileSync("adb", a, { encoding: "utf8", maxBuffer: 64 << 20, timeout: 60000 });
  for (let tries = 1; ; tries++) {
    try {
      return run(...args);
    } catch (e) {
      if (tries === 4 || !/device offline|device '[^']*' not found|no devices/.test(`${e.stderr} ${e.message}`)) throw e;
      run("wait-for-device");
    }
  }
}

// screen lists what Android itself shows, for what is outside the app's page.
function screen() {
  // uiautomator sometimes dies as it starts, mostly just after an app was stopped: an empty screen is asked again.
  try {
    adb("shell", "uiautomator", "dump", "/sdcard/window.xml");
    return adb("shell", "cat", "/sdcard/window.xml").match(/<node [^>]*>/g) ?? [];
  } catch {
    return [];
  }
}
const bounds = (node) => /bounds="\[(\d+),(\d+)\]\[(\d+),(\d+)\]"/.exec(node).slice(1).map(Number);
const tapNode = (node, hold = 0) => {
  const [x1, y1, x2, y2] = bounds(node);
  const at = [(x1 + x2) >> 1, (y1 + y2) >> 1].map(String);
  if (hold) adb("shell", "input", "swipe", ...at, ...at, String(hold));
  else adb("shell", "input", "tap", ...at);
};
async function find(pattern, tries = 15) {
  for (let i = 0; i < tries; i++, await sleep(1000)) {
    const node = screen().find((n) => pattern.test(n));
    if (node) return node;
  }
  return null;
}

// A finger on the glass: the page's points become the screen's, from where Android has put the web view.
let view = null;
async function onScreen(page, { x, y }) {
  if (!view) {
    const node = await find(/class="android\.webkit\.WebView"/);
    if (!node) throw new Error("Android shows no web view");
    const [x1, y1, x2] = bounds(node);
    view = { x: x1, y: y1, scale: (x2 - x1) / (await page.ev(() => innerWidth)) };
  }
  return [view.x + x * view.scale, view.y + y * view.scale].map((n) => String(Math.round(n)));
}
const gestures = {
  async tap(page, p) {
    adb("shell", "input", "tap", ...(await onScreen(page, p)));
  },
  async longPress(page, p) {
    const at = await onScreen(page, p);
    adb("shell", "input", "swipe", ...at, ...at, "900");
  },
};

async function open() {
  view = null;
  adb("shell", "am", "start", "-W", "-n", `${APP}/.MainActivity`);
  let socket = "";
  for (let i = 0; i < 60 && !socket; i++, await sleep(500)) {
    const pid = (() => { try { return adb("shell", "pidof", APP).trim(); } catch { return ""; } })();
    if (pid && adb("shell", "cat", "/proc/net/unix").includes(`webview_devtools_remote_${pid}`)) socket = `webview_devtools_remote_${pid}`;
  }
  if (!socket) throw new Error("the app's page cannot be reached for debugging");
  adb("forward", "tcp:9222", `localabstract:${socket}`);
  let target;
  for (let i = 0; i < 40 && !target; i++, await sleep(500)) {
    target = (await (await fetch("http://127.0.0.1:9222/json", { signal: AbortSignal.timeout(5000) })).json()).find((t) => t.type === "page");
  }
  if (!target) throw new Error("the app has no page");
  const page = await drive(target.webSocketDebuggerUrl, gestures);
  await page.wait(".shell", { timeout: 60000 });
  return page;
}

const host = {
  // A tagged Bible from CrossWire, STEPBible's lexicon and a commentary: the three kinds of catalogue download.
  texts: [
    { kind: "bible", search: "king james version (1769)", name: "King James Version (1769) with Strongs Numbers and Morphology and CatchWords" },
    { kind: "dictionary", search: "stepbible brief", name: "Greek lexicon (STEPBible brief lexicon, Abbott-Smith)" },
    { kind: "commentary", search: "matthew henry", name: "Matthew Henry's Concise Commentary on the Whole Bible" },
  ],
  second: "kjv",
  shot: async (name) => writeFileSync(join(OUT, `${name}.png`), execFileSync("adb", ["exec-out", "screencap", "-p"], { maxBuffer: 64 << 20 })),
  // choose picks both books in Android's file chooser, as a finger does: hold the first, tap the second.
  async choose() {
    const named = (f) => new RegExp(`text="${f}"`);
    let one = await find(named(BOOKS[0]), 8);
    if (!one) {
      // The chooser may open on a list without the files: its menu leads to Downloads.
      const menu = await find(/content-desc="Show roots"/);
      if (menu) tapNode(menu);
      const downloads = await find(/text="Downloads"/);
      if (downloads) tapNode(downloads);
      one = await find(named(BOOKS[0]));
    }
    if (!one) throw new Error(`Android's file chooser does not show ${BOOKS[0]}`);
    tapNode(one, 900);
    const two = await find(named(BOOKS[1]));
    if (!two) throw new Error(`Android's file chooser does not show ${BOOKS[1]}`);
    tapNode(two);
    const done = await find(/text="(SELECT|Select|OPEN|Open)"/);
    if (!done) throw new Error("Android's file chooser has no button to finish with");
    tapNode(done);
    view = null;
  },
  async back(page) {
    // With the keyboard up, Android's first Back only puts it away.
    if (/mInputShown=true/.test(adb("shell", "dumpsys", "input_method"))) adb("shell", "input", "keyevent", "4");
    adb("shell", "input", "keyevent", "4");
    await sleep(700);
  },
  // swipe draws a finger across the glass, between two of the page's points.
  async swipe(page, from, to) {
    const a = await onScreen(page, from), b = await onScreen(page, to);
    adb("shell", "input", "swipe", ...a, ...b, "200");
    await sleep(1500);
  },
  async rotate(side) {
    adb("shell", "settings", "put", "system", "accelerometer_rotation", "0");
    adb("shell", "settings", "put", "system", "user_rotation", side ? "1" : "0");
    await sleep(2500);
    view = null;
  },
  async paste() {
    adb("shell", "input", "keyevent", "279");
    await sleep(700);
  },
  // Android asks where to save the file.
  async save() {
    const save = await find(/text="(SAVE|Save)"/);
    if (!save) throw new Error("Android did not ask where to save the file");
    tapNode(save);
    view = null;
  },
  async reopen() {
    adb("shell", "am", "force-stop", APP);
    return open();
  },
};

// updated: this version has just been installed over an earlier one that had a note in it. The note is still there,
// and the first Bible, which the earlier version could not download, now arrives.
async function updated(page) {
  const notes = await page.run("note.list", { limit: 20 });
  if (!JSON.stringify(notes).includes("kept-from-the-old-version")) throw new Error(`the note from before the update is gone: ${JSON.stringify(notes)}`);
  await steps[0].run({ host, page });
}

let page;
try {
  if (process.argv[2] === "updated") {
    page = await open();
    await within(5 * 60000, "updating", updated(page));
    console.log("::notice::Updating over the earlier version kept its note, and the first Bible downloaded.");
    process.exit(0);
  }
  adb("shell", "pm", "clear", APP);
  // Swiping from the side for Back, as most phones do now. Set before the app starts, because a change restarts its window.
  adb("shell", "cmd", "overlay", "enable-exclusive", "--category", "com.android.internal.systemui.navbar.gestural");
  await sleep(10000);
  writeFileSync(join(OUT, BOOKS[0]), commentary());
  writeFileSync(join(OUT, BOOKS[1]), pdf(["Lecture one: assurance in Romans 8.", "Lecture two: the love of God in Christ."]));
  for (const f of BOOKS) adb("push", join(OUT, f), `/sdcard/Download/${f}`);
  page = await open();
  await within(20 * 60000, "the whole journey", student(host, page));
  console.log("::notice::The Android journey passed.");
  process.exit(0);
} catch (e) {
  page = e.page ?? page;
  await host.shot("failed").catch(() => {});
  const said = page ? await within(10000, "reading the page", page.ev(() => [...document.querySelectorAll(".msg.error, .first-status")].map((m) => m.textContent).join("\n"))).catch(() => "") : "";
  // Where the page was, since the screenshot cannot be read from the log.
  const where = page ? await within(10000, "reading the page", page.ev(() => JSON.stringify({ at: location.hash, size: [innerWidth, innerHeight], keyboard: document.documentElement.hasAttribute("data-keyboard"), bar: !!document.querySelector(".phone-bar")?.checkVisibility(), text: document.body.innerText.slice(0, 300) }))).catch((x) => x.message) : "";
  const log = adb("logcat", "-d").split("\n").filter((l) => /Glossa|GoLog|AndroidRuntime|FATAL/.test(l) && !/s_gl|elf_dynamic/.test(l)).slice(-20);
  const report = [`Android journey failed at "${e.step ?? "start"}": ${e.message}`, where, said, ...log].filter(Boolean).join("\n");
  console.log(`::error::${report.replace(/%/g, "%25").replace(/\r?\n/g, "%0A")}`);
  process.exit(1);
}
