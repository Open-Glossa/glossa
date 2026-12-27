// The student's first day on the phone, in the installed app on an emulator, with the real catalogues (run by
// scripts/check-android.sh): an empty install, the first screen's download, reading, a second Bible, a lexicon and a
// commentary, a book from the phone's own file chooser, a note, and everything still there after a restart.
// The desktop journey cannot see what only goes wrong on Android, such as a folder the app may not write to.
import { execFileSync } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { _android as android } from "playwright-core";
import { commentary } from "./journey-steps.mjs";

const APP = "io.github.perlsowisdom.glossa";
const OUT = "build/android-journey";
const BOOK_FILE = "romans-commentary.epub";
mkdirSync(OUT, { recursive: true });

const adb = (...args) => execFileSync("adb", args, { encoding: "utf8", maxBuffer: 64 << 20 });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const shot = (name) => writeFileSync(join(OUT, `${name}.png`), execFileSync("adb", ["exec-out", "screencap", "-p"], { maxBuffer: 64 << 20 }));

const [device] = await android.devices();
if (!device) throw new Error("no emulator");

async function open() {
  adb("shell", "am", "start", "-W", "-n", `${APP}/.MainActivity`);
  const view = await device.webView({ pkg: APP }, { timeout: 60000 });
  const page = await view.page();
  page.setDefaultTimeout(30000);
  await page.locator(".reader").first().waitFor({ state: "attached" });
  return page;
}

const run = (page, id, params = {}) =>
  page.evaluate(async ([id, params]) => JSON.parse(await window.go.main.App.Run(id, params)), [id, JSON.stringify(params)]);

const go = (page, hash) => page.evaluate((h) => { location.hash = h; }, hash);

// read opens Romans 8 as a reader does and waits for its first verse in this Bible.
async function read(page, module) {
  await go(page, "#reader");
  const place = page.locator(".place-input:visible").first();
  await place.click();
  await page.locator(".place-input:visible").first().fill("Romans 8");
  await page.keyboard.press("Enter");
  const verse = page.locator(`.doc-bible .vt[data-module="${module}"][data-tb="45008001"]`).first();
  await verse.waitFor();
  const text = await verse.innerText();
  if (!/condemnation/i.test(text)) throw new Error(`Romans 8:1 in ${module} reads: ${text}`);
}

// install gets one text from Get Bibles: choose the kind, search its name, Install, agree.
async function install(page, kind, search, name) {
  await go(page, "#bibles");
  const s = page.locator("section[aria-label='Get Bibles']");
  await s.getByLabel("What to get").selectOption(kind);
  await s.getByLabel("Search Bibles").fill(search);
  await s.getByRole("button", { name: `Install ${name}`, exact: true }).first().click();
  await s.getByRole("dialog").getByRole("button", { name: "Install", exact: true }).click();
  const said = s.locator(".msg:visible").filter({ hasText: `Installed ${name}` }).or(s.locator(".msg.error:visible")).first();
  await said.waitFor({ timeout: 240000 });
  const text = await said.innerText();
  if (!text.startsWith("Installed")) throw new Error(`Installing ${name}: ${text}`);
}

// tapOnScreen taps something outside the app's page, such as a file in Android's chooser.
async function tapOnScreen(pattern, what) {
  for (let i = 0; i < 30; i++) {
    adb("shell", "uiautomator", "dump", "/sdcard/window.xml");
    const xml = adb("shell", "cat", "/sdcard/window.xml");
    const node = (xml.match(/<node [^>]*>/g) ?? []).find((n) => pattern.test(n));
    const b = node && /bounds="\[(\d+),(\d+)\]\[(\d+),(\d+)\]"/.exec(node);
    if (b) {
      adb("shell", "input", "tap", String((+b[1] + +b[3]) >> 1), String((+b[2] + +b[4]) >> 1));
      return;
    }
    // The chooser may open on a list without the file: its menu leads to Downloads.
    if (i === 8) await tapOnScreen(/content-desc="Show roots"/, "the chooser's menu").then(() => tapOnScreen(/text="Downloads"/, "Downloads"));
    await sleep(1000);
  }
  throw new Error(`${what} did not show on the phone`);
}

let page;
let step = "start";
const at = (name) => { step = name; console.log(`== ${name}`); };
try {
  at("a fresh install offers a first Bible");
  adb("shell", "pm", "clear", APP);
  page = await open();
  const first = page.getByRole("region", { name: "Pick a Bible" });
  await first.waitFor();
  shot("1-first-start");

  at("download the Berean Standard Bible from the first screen");
  await first.getByRole("button", { name: "Download" }).click();
  const failed = first.locator(".first-status", { hasText: "did not work" });
  await first.waitFor({ state: "detached", timeout: 240000 }).catch(async (e) => {
    throw (await failed.count()) ? new Error(await failed.innerText()) : e;
  });

  at("read Romans 8");
  await read(page, "bsb");
  shot("2-reading");

  at("get a second Bible, a lexicon and a commentary");
  await run(page, "bible.sources", { refresh: true });
  await install(page, "bible", "king james version (1769)", "King James Version (1769) with Strongs Numbers and Morphology and CatchWords");
  await install(page, "dictionary", "stepbible brief", "Greek lexicon (STEPBible brief lexicon, Abbott-Smith)");
  await install(page, "commentary", "matthew henry", "Matthew Henry's Concise Commentary on the Whole Bible");
  shot("3-installed");

  at("add a book with the phone's file chooser");
  const file = join(OUT, BOOK_FILE);
  writeFileSync(file, commentary());
  adb("push", file, `/sdcard/Download/${BOOK_FILE}`);
  await go(page, "#library");
  await page.locator(".view:visible").getByRole("button", { name: /^Add books/ }).first().click();
  await page.getByRole("menuitem", { name: /Choose files/ }).click();
  await tapOnScreen(new RegExp(`text="${BOOK_FILE}"`), BOOK_FILE);
  // Several files can be chosen, so the chooser may wait to be told that this is all.
  await sleep(2000);
  if ((await run(page, "library.items", { limit: 5 })).total === 0) await tapOnScreen(/text="(SELECT|Select|OPEN|Open)"/, "the chooser's Open button").catch(() => {});
  let books = 0;
  for (let i = 0; i < 60 && !books; i++, await sleep(1000)) books = (await run(page, "library.items", { limit: 5 })).total;
  if (!books) throw new Error("the book did not arrive in the library");
  shot("4-library");

  at("write a note");
  await run(page, "note.create", { title: "Assurance", body: "No condemnation for those in Christ." });

  at("close the app and open it again");
  adb("shell", "am", "force-stop", APP);
  page = await open();
  if (await page.getByRole("region", { name: "Pick a Bible" }).count()) throw new Error("the first screen came back");
  const modules = (await run(page, "bible.modules", { kind: "all" })).map((m) => m.id);
  if (modules.length < 4) throw new Error(`installed texts after the restart: ${modules.join(", ")}`);
  if ((await run(page, "library.items", { limit: 5 })).total < books) throw new Error("the book is gone after the restart");
  if (!(await run(page, "note.list", { limit: 20 })).some((n) => n.title === "Assurance")) throw new Error("the note is gone after the restart");
  await read(page, "bsb");
  shot("5-after-restart");

  console.log("::notice::The Android journey passed: download, read, lexicon, commentary, book, note, restart.");
  await device.close();
} catch (e) {
  shot("failed");
  const said = (await page?.locator(".msg.error:visible, .first-status:visible").allInnerTexts().catch(() => [])) ?? [];
  const log = adb("logcat", "-d").split("\n").filter((l) => /Glossa|GoLog|AndroidRuntime|FATAL/.test(l) && !/s_gl|elf_dynamic/.test(l)).slice(-20);
  const report = [`Android journey failed at "${step}": ${e.message}`, ...said, ...log].join("\n");
  console.log(`::error::${report.replace(/%/g, "%25").replace(/\r?\n/g, "%0A")}`);
  process.exit(1);
}
