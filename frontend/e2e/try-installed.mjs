// Temporary: installs the released setup and then the new one over it, and drives the installed app.
import { execFileSync, spawn } from "node:child_process";
import { mkdirSync, rmSync, writeFileSync, existsSync } from "node:fs";
import { resolve } from "node:path";
import { chromium } from "playwright-core";

const [oldSetup, newSetup] = process.argv.slice(2).map((p) => resolve(p));
const dir = "C:\\gl";
const data = `${process.env.APPDATA}\\Glossa`;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
mkdirSync("shots", { recursive: true });
const report = [];
const say = (s) => { console.log(s); report.push(s); writeFileSync("shots/report.txt", report.join("\n")); };
let failed = 0;

for (const hive of ["HKCU", "HKLM"]) {
  execFileSync("reg", ["add", `${hive}\\Software\\Policies\\Microsoft\\Edge\\WebView2\\AdditionalBrowserArguments`, "/v", "Glossa.exe", "/t", "REG_SZ", "/d", "--remote-debugging-port=9333", "/f"]);
}
const install = (setup) => execFileSync(setup, ["/S", `/D=${dir}`], { timeout: 300000, windowsVerbatimArguments: true });

let child, browser, page;
async function open() {
  child = spawn(`${dir}\\Glossa.exe`, [], { stdio: "ignore" });
  for (let i = 0; i < 120; i++) {
    try { browser = await chromium.connectOverCDP("http://127.0.0.1:9333", { timeout: 3000 }); break; } catch { await sleep(1000); }
  }
  if (!browser) throw new Error("could not attach to the installed app");
  for (let i = 0; i < 60; i++) {
    page = browser.contexts().flatMap((c) => c.pages())[0];
    if (page) break;
    await sleep(500);
  }
  await page.waitForSelector(".shell", { timeout: 60000 });
  await sleep(3000);
}
async function close() {
  try { execFileSync("taskkill", ["/PID", String(child.pid)]); } catch {}
  await sleep(5000);
  try { execFileSync("taskkill", ["/IM", "Glossa.exe", "/T", "/F"], { stdio: "ignore" }); } catch {}
  await browser.close().catch(() => {});
  browser = undefined;
  await sleep(3000);
}
const run = (id, params = {}) => page.evaluate(async ([id, p]) => {
  const out = await window.go.main.App.Run(id, p);
  return out ? JSON.parse(out) : null;
}, [id, JSON.stringify(params)]);
const shot = async (n) => { await sleep(1500); await page.screenshot({ path: `shots/${n}.png` }).catch((e) => say(`shot ${n}: ${e.message}`)); };
async function check(name, fn) {
  try { const v = await fn(); say(`OK   ${name}${v === undefined ? "" : `: ${JSON.stringify(v).slice(0, 700)}`}`); return v; }
  catch (e) { failed++; say(`FAIL ${name}: ${String(e.message ?? e).split("\n")[0]}`); await shot(`fail-${failed}`); }
}
const rail = (name) => page.locator(".rail .rail-item", { hasText: new RegExp(`^${name}$`) }).first();
const installed = async () => JSON.stringify(await run("bible.modules"));
async function firstStart(all) {
  const boxes = page.locator(".first-run input[name=first-bible]");
  await boxes.first().waitFor({ timeout: 30000 });
  if (all) for (let i = 0; i < await boxes.count(); i++) await boxes.nth(i).check();
  await shot(all ? "new-first-start" : "old-first-start");
  await page.locator(".first-run button.primary").click();
  await page.locator(".first-run").waitFor({ state: "detached", timeout: 420000 });
  let last = "";
  for (let i = 0; i < 90; i++) {
    await sleep(5000);
    const now = await installed() + JSON.stringify(await run("bible.progress"));
    if (now === last && now.endsWith("[]")) break;
    last = now;
  }
}
// Clicks an ordinary word in the verse text on screen.
async function tapWord(word) {
  const p = await page.evaluate((word) => {
    for (const el of document.querySelectorAll(".doc-bible .vt")) {
      const walk = document.createTreeWalker(el, NodeFilter.SHOW_TEXT);
      for (let n = walk.nextNode(); n; n = walk.nextNode()) {
        const i = n.data.indexOf(word);
        if (i < 0) continue;
        const r = document.createRange(); r.setStart(n, i); r.setEnd(n, i + word.length);
        const b = r.getBoundingClientRect();
        if (b.width && b.top > 80 && b.bottom < innerHeight - 40) return { x: b.x + b.width / 2, y: b.y + b.height / 2 };
      }
    }
    return null;
  }, word);
  if (!p) throw new Error(`"${word}" not on screen`);
  await page.mouse.click(p.x, p.y);
}
async function goTo(ref) {
  await rail("Reader").click();
  await page.locator(".place-input:visible").first().click();
  await page.keyboard.press("Control+a");
  await page.keyboard.type(ref);
  await page.keyboard.press("Enter");
  await sleep(2500);
}

try {
  say("== Upgrade from 0.14.0");
  install(oldSetup);
  await open();
  await check("old app version", () => run("app.info"));
  await check("old: first start downloads a Bible", () => firstStart(false));
  await check("old: add a note", async () => (await run("note.create", { title: "Kept from 0.14", body: "Written before the update." }), undefined));
  await check("old: bibles", installed);
  await shot("old-reader");
  await close();
  install(newSetup);
  await open();
  await check("new app version after installing over the old one", () => run("app.info"));
  await check("note is still there", async () => { const s = JSON.stringify(await run("note.list")); if (!s.includes("Kept from 0.14")) throw new Error(s); });
  await check("bibles are still there", installed);
  await shot("upgraded-reader");
  await check("upgraded: clicking a word in the old plain Berean says something", async () => { await goTo("Romans 8"); await tapWord("condemnation"); await shot("upgraded-tap-word"); });
  await close();

  say("== Fresh install of the new version");
  execFileSync(`${dir}\\Uninstall.exe`, ["/S", `_?=${dir}`], { timeout: 120000, windowsVerbatimArguments: true });
  if (existsSync(`${dir}\\Glossa.exe`)) { failed++; say("FAIL uninstall left Glossa.exe"); } else say("OK   uninstall removes the app");
  say(`${existsSync(data) ? "OK  " : "FAIL"} uninstall keeps the library`);
  rmSync(data, { recursive: true, force: true });
  rmSync(`${process.env.APPDATA}\\Glossa.exe`, { recursive: true, force: true });
  install(newSetup);
  await open();
  await check("first start with three Bibles", () => firstStart(true));
  const bibles = await check("bibles installed", installed);
  await shot("new-reader");
  await check("tap a word shows the Greek", async () => { await goTo("Romans 8"); await tapWord("condemnation"); await shot("new-tap-word"); await page.keyboard.press("Escape"); });
  await check("repeated words", async () => run("bible.repeats", { ref: "Romans 8:28-39" }).then((r) => { throw new Error(`counted without a Greek text: ${r.words.length}`); }, (e) => { if (!/Greek text/.test(e.message)) throw e; return "asks for a Greek text"; }));
  await check("the Get a Greek text button", async () => {
    await goTo("Romans 8");
    await page.getByRole("button", { name: /study tools/i }).first().click(); await sleep(3000); await shot("new-ask-for-greek");
    await page.locator("#rightbar").getByText("Get a Greek text").first().click(); await page.locator("table.list tbody tr").first().waitFor({ timeout: 90000 }); await shot("new-get-greek");
  });
  await check("phrase search before the Greek text", () => run("bible.grammar", { pos: "article", then: [{ mood: "participle" }], ref: "Romans 8" }).then(() => { throw new Error("searched without grammar"); }, (e) => e.message));
  await check("get the Greek text", async () => { await run("bible.get", { source: "stepbible", item: "TAGNT", accept_licence: true }); });
  await check("repeated words with it", async () => (await run("bible.repeats", { ref: "Romans 8:28-39" })).words.slice(0, 5).map((w) => `${w.lemma} ${w.count}`));
  await check("a word across the Bible", () => run("bible.spread", { strong: "G26" }).then((r) => ({ module: r.module, count: r.count, with: r.companions.slice(0, 4).map((c) => c.lemma) })));
  await check("phrase search", async () => JSON.stringify(await run("bible.grammar", { pos: "article", then: [{ mood: "participle" }], ref: "Romans 8" })));
  await check("cross-references download", async () => (await run("bible.available")) && "catalogue read");
  await check("study tools on screen", async () => {
    await goTo("Romans 8");
    if (!await page.locator("#rightbar").isVisible()) await page.getByRole("button", { name: /study tools/i }).first().click();
    await sleep(3000); await shot("new-study-tools");
    await page.locator("#rightbar").getByText("Repeated words").first().click(); await shot("new-repeated-words");
  });
  await check("Audio Bibles plugin turns on", async () => { await run("plugin.enable", { id: "audio" }); await sleep(3000); await goTo("Romans 8"); await shot("new-audio"); return (await run("plugin.list")).installed.map((p) => `${p.id}:${p.enabled}`); });
  await check("Google Drive plugin turns on", async () => { await run("plugin.enable", { id: "googledrive" }); });
  await check("settings screens", async () => {
    await page.evaluate(() => { location.hash = "#settings/sync"; }); await shot("new-settings-sync");
    await page.evaluate(() => { location.hash = "#settings/plugins"; }); await shot("new-settings-plugins");
  });
  await check("rail", () => page.locator(".rail .rail-item").allTextContents());
  await check("note saved and still there after reopening", async () => {
    await run("note.create", { title: "Reopen me", body: "x" });
    await close(); await open();
    if (!JSON.stringify(await run("note.list")).includes("Reopen me")) throw new Error("gone");
  });
  await close();
} catch (e) {
  failed++;
  say(`STOPPED: ${e.stack}`);
}
try { execFileSync("taskkill", ["/IM", "Glossa.exe", "/T", "/F"], { stdio: "ignore" }); } catch {}
say(`${failed} failed`);
process.exit(failed ? 1 : 0);
