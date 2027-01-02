// Checks the web version (scripts/build-web.sh first) in a real browser: the Go core starts, a book can be added and a
// note exported, and both are still there after a reload. It uses no network beyond its own server.
//
//   node e2e/web.mjs          # uses the installed Chrome
//   CHROMIUM=/path node e2e/web.mjs

import assert from "node:assert/strict";
import { readFile, stat } from "node:fs/promises";
import { createServer } from "node:http";
import { dirname, extname, join, normalize, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright-core";

const site = resolve(dirname(fileURLToPath(import.meta.url)), "..", "..", "build", "web");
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
// Served from a folder, as on GitHub Pages or not, the page must find its files: all its addresses are relative.
const url = `http://127.0.0.1:${server.address().port}/`;

const browser = await chromium.launch(process.env.CHROMIUM ? { executablePath: process.env.CHROMIUM } : { channel: "chrome" });
try {
  const context = await browser.newContext({ acceptDownloads: true });
  const page = await context.newPage();
  const errors = [];
  page.on("pageerror", (e) => errors.push(e.message));
  const ready = () => page.waitForSelector("#web-notice", { state: "detached", timeout: 120_000 });
  const run = (id, params = {}) => page.evaluate(async ([id, params]) => JSON.parse(await window.go.main.App.Run(id, JSON.stringify(params))), [id, params]);

  await page.goto(url);
  await ready();
  await page.getByRole("button", { name: "Download", exact: true }).click();
  assert.match(await page.textContent("dialog.confirm"), /saved only in this browser/);
  await page.getByRole("button", { name: "Cancel" }).click();

  const [chooser] = await Promise.all([page.waitForEvent("filechooser"), page.evaluate(() => { window.picked = window.go.main.App.PickFiles("Add"); })]);
  await chooser.setFiles({ name: "grace.md", mimeType: "text/markdown", buffer: Buffer.from("# Grace\n\nBy grace you have been saved through faith.\n") });
  await run("library.add", { paths: await page.evaluate(() => window.picked) });
  await run("search.index");
  const note = await run("note.create", { title: "Idea", body: "Grace first." });

  const download = page.waitForEvent("download"); download.catch(() => {});
  await page.evaluate(async (id) => {
    const path = await window.go.main.App.SaveFile("Save", "idea.docx", "docx");
    await window.go.main.App.Run("export.make", JSON.stringify({ sources: [{ kind: "note", id }], format: "docx", path, replace: true }));
  }, note.id);
  assert.equal((await download).suggestedFilename(), "idea.docx");

  // .leaf files are read by an engine the browser runs beside the Go core.
  const [leafChooser] = await Promise.all([page.waitForEvent("filechooser"), page.evaluate(() => { window.picked = window.go.main.App.PickFiles("Add"); })]);
  await leafChooser.setFiles({ name: "john.leaf", mimeType: "text/plain", buffer: Buffer.from("v11n eng\nby source:tester\ntitle \"Notes\"\n@JHN.3.16\n  note:\n    Loved.\n") });
  const [leafPath] = await page.evaluate(() => window.picked);
  const leaf = (await run("bible.install", { path: leafPath })).module;
  assert.equal(leaf.verse_count, 1);

  // The Rust core lists the installed modules and reads them.
  assert.deepEqual((await run("bible.modules", { kind: "commentary" })).map((m) => m.id), [leaf.id]);
  assert.match((await run("bible.read", { module: leaf.id, ref: "John 3:16" })).verses[0].text, /Loved/);
  assert.equal((await run("bible.search", { query: "loved", modules: [leaf.id] })).length, 1);
  assert.equal((await run("reference.for_passage", { ref: "John 3:16", modules: [leaf.id] })).commentaries[0].module, leaf.id);

  // A Bible file is read and written as a module by the Rust core.
  const [usfmChooser] = await Promise.all([page.waitForEvent("filechooser"), page.evaluate(() => { window.picked = window.go.main.App.PickFiles("Add"); })]);
  await usfmChooser.setFiles({ name: "jude.usfm", mimeType: "text/plain", buffer: Buffer.from("\\id JUD\n\\c 1\n\\v 1 Jude, a servant.\n") });
  const [usfmPath] = await page.evaluate(() => window.picked);
  const jude = (await run("bible.install", { path: usfmPath, id: "jude", name: "Jude" })).module;
  assert.equal(jude.verse_count, 1);
  assert.match((await run("bible.read", { module: "jude", ref: "Jude 1" })).verses[0].text, /servant/);

  // Citations are formatted by the Rust core too.
  const cited = await run("csl.render", { style: "apa", items: [{ id: "a", type: "book", title: "Grace", author: [{ family: "Roe", given: "Jane" }], issued: { "date-parts": [[2001]] } }], clusters: [{ cites: [{ item: "a" }] }] });
  assert.equal(cited.citations[0].output, "(Roe, 2001)");

  // A plugin runs in an instance of the Rust core of its own, which calls back into the Go program.
  await run("plugin.add_back", { id: "lectionaries" });
  await run("plugin.enable", { id: "lectionaries" });
  const { sources } = await run("lectionary.sources");
  assert.ok(sources.length >= 8, "lectionaries");
  assert.ok((await run("lectionary.days", { source: sources[0].key, from: "2027-01-03" })).days.length > 0);

  await page.reload();
  await ready();
  assert.deepEqual((await run("note.list")).map((n) => n.title), ["Idea"]);
  assert.match(JSON.stringify(await run("search.query", { query: "faith" })), /saved through/);

  const second = await context.newPage();
  await second.goto(url);
  await second.getByText("OpenGlossa is open in another tab").waitFor();
  assert.deepEqual(errors, []);
  console.log("web: ok");
} finally {
  await browser.close();
  server.close();
}
