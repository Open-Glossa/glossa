// The screen check (docs/design.md, Before a release): opens every screen, menu and dialog of the web version at
// computer, phone and narrow phone size, light and dark and with large text, saves a picture of each, and fails on the
// rules a machine can judge. What a machine cannot judge is the design lead's verdict on each picture, kept in
// docs/design-review.md. Build first with scripts/build-web.sh.
//
//   node e2e/screens.mjs              take the pictures (build/screens), run the rules, ask for a verdict on new screens
//   node e2e/screens.mjs --release    also require a current PASS for every screen
//   node e2e/screens.mjs --update     accept today's rule findings as the known list, and refresh the review table
//   node e2e/screens.mjs --update --from screens.json   the same from a CI run's results (its screens artifact)
//   node e2e/screens.mjs --only plans only the screens whose name holds "plans" (rules only)
//
//   CHROMIUM=/path node e2e/screens.mjs      (otherwise the installed Chrome)

import { createHash } from "node:crypto";
import { existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { readFile, stat } from "node:fs/promises";
import { createServer } from "node:http";
import { dirname, extname, join, normalize, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright-core";
import { audit } from "./screen-rules.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const repo = resolve(here, "..", "..");
const site = join(repo, "build", "web");
const out = join(repo, "build", "screens");
const KNOWN = join(here, "screens.known.json");
const REVIEW = join(repo, "docs", "design-review.md");
const args = process.argv.slice(2);
const only = args.includes("--only") ? args[args.indexOf("--only") + 1] : "";
const from = args.includes("--from") ? JSON.parse(readFileSync(args[args.indexOf("--from") + 1], "utf8")) : null;

const PASSES = [
  { name: "computer", width: 1280, height: 800 },
  { name: "phone", width: 390, height: 844, phone: true },
  { name: "narrow", width: 320, height: 640, phone: true },
];
const SCHEMES = ["light", "dark"];
const SETTINGS = ["appearance", "reading", "books", "online", "library", "storage", "export", "import", "logos", "sync", "model", "privacy", "plugins", "plugins-browse", "apps", "about", "commands", "plugin-lectionaries"];
const VIEWS = ["search", "library", "bibles", "fromlogos", "timeline", "reader", "study", "notes", "sermons", "highlights", "lists", "plans", "reports", "templates", "bin", "documents"];
const LONG = "A very long title that a person might really give to something they care about, Romans 8:28-39 and onwards";

const TYPES = { ".html": "text/html", ".js": "text/javascript", ".mjs": "text/javascript", ".css": "text/css", ".wasm": "application/wasm" };
const server = createServer(async (req, res) => {
  const path = normalize(decodeURIComponent(new URL(req.url, "http://x").pathname));
  const file = join(site, path.endsWith("/") ? path + "index.html" : path);
  try {
    await stat(file);
    res.writeHead(200, { "Content-Type": TYPES[extname(file)] ?? "application/octet-stream" }).end(await readFile(file));
  } catch {
    res.writeHead(404).end();
  }
});
await new Promise((ok) => server.listen(0, "127.0.0.1", ok));
const url = `http://127.0.0.1:${server.address().port}/`;
if (!from) rmSync(out, { recursive: true, force: true });
mkdirSync(out, { recursive: true });

const proxy = process.env.HTTPS_PROXY ? { server: process.env.HTTPS_PROXY, bypass: "127.0.0.1,localhost" } : undefined;
process.env.PLAYWRIGHT_DISABLE_FORCED_CHROMIUM_PROXIED_LOOPBACK = "1"; // the site is served here, past any proxy
const browser = from ? null : await chromium.launch({ ...(process.env.CHROMIUM ? { executablePath: process.env.CHROMIUM } : { channel: "chrome" }), proxy });

const findings = new Map(); // "screen | rule | element" -> where it was seen
const screens = new Map(); // screen id -> Set of what its elements look like
const broken = [];

const slug = (s) => s.toLowerCase().replace(/[0-9]+/g, "").replace(/[^a-z]+/g, "-").replace(/^-|-$/g, "").slice(0, 30) || "menu";
// settle waits until the page has stopped changing, so a list still loading is not taken for the screen.
async function settle(page) {
  let last = -1;
  for (let i = 0; i < 20; i++) {
    await page.waitForTimeout(150);
    const size = await page.evaluate(() => document.body.innerHTML.length);
    if (size === last) return;
    last = size;
  }
}

// look records one screen as it is now: its picture, what it is made of, and what breaks a rule.
async function look(page, pass, id) {
  if (only && !id.includes(only)) return;
  await settle(page);
  for (const scheme of SCHEMES) {
    await page.emulateMedia({ colorScheme: scheme, reducedMotion: "reduce" });
    await page.waitForTimeout(120);
    await page.screenshot({ path: join(out, `${id}.${pass.name}.${scheme}.png`) });
    const { problems, looks } = await page.evaluate(audit, { phone: !!pass.phone });
    const set = screens.get(id) ?? new Set();
    for (const l of looks) set.add(`${pass.name} ${l}`);
    screens.set(id, set);
    for (const [rule, what] of problems) {
      const key = `${id.split("~")[0]} | ${rule} | ${what}`; // a menu shows the screen behind it too
      if (!findings.has(key)) findings.set(key, `${pass.name} ${scheme}`);
    }
  }
}

// menus opens everything on the screen that says it opens something, and looks at each.
async function menus(page, pass, id) {
  const openers = "[aria-haspopup]:visible, summary:visible, .new-btn:visible";
  const count = await page.locator(openers).count();
  const seen = new Set();
  for (let i = 0; i < Math.min(count, 14); i++) {
    const at = page.url();
    const b = page.locator(openers).nth(i);
    const label = slug((await b.getAttribute("aria-label").catch(() => "")) || (await b.textContent().catch(() => "")) || "");
    if (seen.has(label)) continue;
    seen.add(label);
    const before = await page.evaluate(() => document.body.innerHTML.length);
    try {
      await b.click({ timeout: 2000 });
    } catch {
      continue; // covered or gone: the screen's own picture shows it
    }
    await settle(page);
    if ((await page.evaluate(() => document.body.innerHTML.length)) !== before) await look(page, pass, `${id}~${label}`);
    await page.keyboard.press("Escape");
    await page.waitForTimeout(100);
    await page.evaluate(() => document.querySelectorAll("dialog[open]").forEach((d) => d.close()));
    if (page.url() !== at) await go(page, new URL(at).hash);
  }
}

async function go(page, hash) {
  await page.evaluate((h) => { location.hash = h; }, hash);
  await settle(page);
}

async function open(pass, init) {
  const context = await browser.newContext({
    viewport: { width: pass.width, height: pass.height },
    ...(pass.phone ? { isMobile: true, hasTouch: true } : {}),
  });
  await context.addInitScript(() => { window.__everyScreen = true; });
  // Only the site and the one Bible source, so the screens are the same on every machine.
  await context.route("**/*", (r) => (/^(127\.0\.0\.1|bible\.helloao\.org)$/.test(new URL(r.request().url()).hostname) ? r.continue() : r.abort()));
  // No fades or slides: a colour caught half way would count as a changed screen.
  await context.addInitScript(() => document.addEventListener("DOMContentLoaded", () => {
    const still = document.createElement("style");
    still.textContent = "*, *::before, *::after { transition: none !important; animation: none !important }";
    document.head.append(still);
  }));
  const page = await context.newPage();
  page.on("pageerror", (e) => broken.push(`${pass.name}: ${e.message}`));
  await page.goto(url);
  await page.waitForSelector("#web-notice", { state: "detached", timeout: 120_000 });
  const run = (cmd, params = {}) => page.evaluate(async ([c, p]) => JSON.parse(await window.go.main.App.Run(c, JSON.stringify(p)) || "null"), [cmd, params]);
  await init?.(page, run);
  return { context, page, run };
}

// fill gives the library one of everything, with long names, and a Bible.
async function fill(page, run, pass) {
  await run("bible.sources", { enable: true, refresh: true });
  await run("bible.get", { source: "helloao", item: "BSB", accept_licence: true });
  // Every screen before there is anything of the person's own: what a newcomer sees.
  await page.reload();
  await page.waitForSelector("#web-notice", { state: "detached", timeout: 120_000 });
  for (const v of VIEWS) {
    await go(page, `#${v}`);
    await look(page, pass, `empty-${v}`);
  }
  await run("plugin.list");
  await run("plugin.enable", { id: "lectionaries" });
  const note = await run("note.create", { title: LONG, body: "# A heading\n\nSome words about Romans 8:28 with a [link](https://example.com/a/very/long/address/that/goes/on/and/on/and/on).\n\n- one\n- two" });
  const sermon = await run("document.create", { kind: "sermon" });
  await run("document.update", { id: sermon.id, title: LONG, kind: "sermon", body: "# First point\n\nText." });
  await run("list.create", { name: LONG, kind: "verses" }).catch((e) => broken.push(`seeding a list: ${e.message}`));
  await run("plan.create", { ranges: ["Romans 1-16"], days: 10, name: LONG }).catch((e) => broken.push(`seeding a plan: ${e.message}`));
  await run("note.create", { title: "Deleted note", body: "x" }).then((n) => run("note.delete", { id: n.id }));
  await page.reload();
  await page.waitForSelector("#web-notice", { state: "detached", timeout: 120_000 });
  return { note: note.id, sermon: sermon.id };
}

async function walk(page, pass, prefix) {
  for (const v of VIEWS) {
    await go(page, `#${v}`);
    await look(page, pass, `${prefix}${v}`);
    await menus(page, pass, `${prefix}${v}`);
  }
}

async function walkPass(pass) {
    // The first screen, before there is a Bible; then every screen with nothing of the person's own in it.
    const fresh = await open(pass);
    await fresh.page.waitForSelector(".first-run .first-choice", { timeout: 60_000 });
    await fresh.page.waitForFunction(() => !document.body.classList.contains("busy"));
    await look(fresh.page, pass, "first-start");
    await fresh.context.close();

    let ids;
    const full = await open(pass, async (page, run) => { ids = await fill(page, run, pass); });
    const { page } = full;
    await walk(page, pass, "");
    for (const s of SETTINGS) {
      await go(page, `#settings/${s}`);
      await look(page, pass, `settings-${s}`);
      await menus(page, pass, `settings-${s}`);
    }
    for (const [id, hash] of [["note", `#notes/note/${ids.note}`], ["sermon", `#sermons/${ids.sermon}`]]) {
      await go(page, hash);
      await look(page, pass, id);
      await menus(page, pass, id);
    }
    await go(page, "#search");
    await page.locator("#search-q:visible").fill("light");
    await page.locator("#search-q:visible").press("Enter");
    await page.waitForTimeout(1500);
    await look(page, pass, "search-results");
    await go(page, "#study");
    await page.evaluate(() => document.dispatchEvent(new Event("glossa:study-tools")));
    await look(page, pass, "study-tools");
    await menus(page, pass, "study-tools");
    // Large text: the same screens at half as big again, as someone who needs it reads them.
    if (pass.name !== "narrow") {
      await go(page, "#reader");
      await page.addStyleTag({ content: "html { font-size: 150% !important; }" });
      for (const v of VIEWS) {
        await go(page, `#${v}`);
        await look(page, { ...pass, name: `${pass.name}-large` }, v);
      }
    }
    await full.context.close();
    console.log(`${pass.name} done`);
}

try {
  if (!from) await Promise.all(PASSES.map(walkPass)); // each has a browser library of its own
} finally {
  await browser?.close();
  server.close();
}

// Spacing is read from the style sheets: every padding, margin and gap in px is on the scale of docs/design.md.
const SCALE = new Set([0, 1, 2, 4, 8, 12, 16, 20, 24, 32, 40, 48, 64]);
const PHONE_ONLY = new Set([6, 14]); // the phone exceptions
for (const file of only ? [] : ["style.css", "desktop.css", "phone.css", "fold.css"]) {
  const css = readFileSync(join(here, "..", "src", file), "utf8").replace(/\/\*[\s\S]*?\*\//g, "");
  for (const [, selector, body] of css.matchAll(/([^{};]+)\{([^{}]*)\}/g)) {
    for (const [, prop, value] of body.matchAll(/(?:^|;)\s*((?:padding|margin|gap|row-gap|column-gap)[a-z-]*)\s*:([^;]+)/g)) {
      const off = [...value.matchAll(/(-?[\d.]+)px/g)].map((m) => Math.abs(Number(m[1]))).filter((n) => !SCALE.has(n) && !(file === "phone.css" && PHONE_ONLY.has(n)));
      if (off.length) findings.set(`${file} | spacing off the scale | ${selector.trim().replace(/\s+/g, " ")} { ${prop}: ${value.trim()} }`, "style sheet");
    }
  }
}

// The verdicts: one row a screen in docs/design-review.md, carried over while the screen looks as it did.
const markOf = (id) => createHash("sha256").update([...screens.get(id)].sort().join("\n")).digest("hex").slice(0, 10);
const marks = from ? from.screens : Object.fromEntries([...screens.keys()].sort().map((id) => [id, markOf(id)]));
const all = from ? new Map(from.findings) : findings;
const errors = from ? from.broken : broken;
if (!from) writeFileSync(join(out, "screens.json"), JSON.stringify({ screens: marks, findings: [...all].sort(), broken }, null, 1));

const first = !existsSync(REVIEW);
const rows = new Map((first ? "" : readFileSync(REVIEW, "utf8")).split("\n")
  .map((l) => /^\| `([^`]+)` \| (\w+) \| ([^|]*) \| (\w*) \|/.exec(l)).filter(Boolean)
  .map(([, id, verdict, reason, seen]) => [id, { verdict, reason: reason.trim(), seen }]));
const ids = only ? [] : Object.keys(marks);
// Not judged since it appeared or changed: the pull request that did it has to get it judged.
const unjudged = ids.filter((id) => !rows.has(id) || rows.get(id).seen !== marks[id] || ["NEW", "CHANGED"].includes(rows.get(id).verdict));
const unpassed = ids.filter((id) => rows.get(id)?.verdict !== "PASS" || rows.get(id).seen !== marks[id]);

const known = new Set(existsSync(KNOWN) ? JSON.parse(readFileSync(KNOWN, "utf8")) : []);
const added = [...all.keys()].filter((k) => !known.has(k)).sort();

if (args.includes("--update") && !only) {
  writeFileSync(KNOWN, JSON.stringify([...all.keys()].sort(), null, 1) + "\n");
  const head = first
    ? "# Design review\n\nThe design lead's verdict on every screen (docs/design.md, Before a release). Take the pictures with\n`node frontend/e2e/screens.mjs`, or download them from a pull request's `frontend` run. Set each verdict to PASS or\nFAIL with a reason, and keep the mark, which says what the screen looked like when judged.\n\n- NEW, CHANGED: the pull request cannot merge until these are judged.\n- PENDING, FAIL: no release until every screen is PASS.\n\n| Screen | Verdict | Reason | Mark |\n|---|---|---|---|\n"
    : readFileSync(REVIEW, "utf8").split("\n| `")[0].replace(/\n*$/, "\n");
  writeFileSync(REVIEW, head + Object.keys(marks).map((id) => {
    const row = rows.get(id);
    if (row && row.seen === marks[id]) return `| \`${id}\` | ${row.verdict} | ${row.reason} | ${row.seen} |`;
    return `| \`${id}\` | ${first ? "PENDING" : row ? "CHANGED" : "NEW"} |  | ${marks[id]} |`;
  }).join("\n") + "\n");
}

console.log(`${Object.keys(marks).length} screens, pictures in build/screens.`);
console.log(`${all.size} rule findings, ${all.size - added.length} already known, ${added.length} new.`);
for (const k of added) console.log(`  NEW  ${k}  (${all.get(k)})`);
for (const b of errors) console.log(`  BROKE  ${b}`);
const stop = [];
if (!args.includes("--update") && !only) {
  if (added.length) stop.push(`${added.length} new design rule breaks (fix them; --update records them only when the design lead agrees)`);
  if (errors.length) stop.push(`${errors.length} errors while walking the screens`);
  if (unjudged.length) stop.push(`${unjudged.length} new or changed screens to judge: run node e2e/screens.mjs --update, and have the design lead set each verdict in docs/design-review.md: ${unjudged.slice(0, 40).join(", ")}`);
  if (args.includes("--release") && unpassed.length) stop.push(`${unpassed.length} screens lack a current PASS in docs/design-review.md: ${unpassed.slice(0, 40).join(", ")}`);
}
if (stop.length) {
  console.error(stop.join("\n"));
  process.exit(1);
}
