// Updating from the last release must lose nothing. The last release's command line makes a library with a Bible, a
// book, notes, a sermon, highlights, a folder and a collection; this code then opens it, and everything the old one
// showed must still be there, unchanged. No window is needed.
//
//   node e2e/upgrade.mjs [tag]       default: the newest release tag

import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import * as fixtures from "./fixtures.mjs";

const repo = resolve(dirname(fileURLToPath(import.meta.url)), "..", "..");
const git = (...a) => execFileSync("git", a, { cwd: repo, encoding: "utf8" }).trim();
// Not a tag on this very commit: releasing must compare with the release before.
const here = new Set(git("tag", "--points-at", "HEAD").split("\n"));
const tag = process.argv[2] ?? git("tag", "--list", "v*", "--sort=-v:refname").split("\n").find((t) => !here.has(t));
if (!tag) throw new Error("No release tag found (a shallow checkout needs fetch-depth: 0).");

const work = mkdtempSync(join(tmpdir(), "glossa-upgrade-"));
const exe = (name) => join(work, process.platform === "win32" ? `${name}.exe` : name);
const build = (name, cwd) => {
  // A version with a Rust core needs it built first.
  if (existsSync(join(cwd, "scripts", "build-core.sh"))) execFileSync("bash", ["scripts/build-core.sh"], { cwd, stdio: "inherit" });
  execFileSync("go", ["build", "-o", exe(name), "./cmd/glossa"], { cwd, stdio: "inherit" });
};
const old = join(work, "old-source");
git("worktree", "add", "--detach", old, tag);
try {
  build("old", old);
} finally {
  git("worktree", "remove", "--force", old);
}
build("new", repo);

const lib = join(work, "library", "library.db");
mkdirSync(dirname(lib), { recursive: true });
const run = (which, command, params = {}) => JSON.parse(execFileSync(exe(which), ["-library", lib, "run", command, "-"], { input: JSON.stringify(params), encoding: "utf8", maxBuffer: 1 << 28 }));

// What a person would have made with the last release.
const usfm = join(work, "test.usfm");
writeFileSync(usfm, "\\id JHN\n\\h John\n\\c 3\n\\p\n\\v 16 For God so loved the world.\n\\v 17 For God did not send his Son to condemn the world.\n");
run("old", "bible.install", { path: usfm, id: "upg", name: "Upgrade Test Bible", abbreviation: "UPG", language: "en" });
const book = join(work, "Grace and Hope.epub");
writeFileSync(book, fixtures.epub());
run("old", "library.add", { paths: [book], into: join(work, "books") });
const folder = run("old", "folder.create", { name: "Romans" });
const note = run("old", "note.create", { title: "Upgrade note", body: "**Bold** words and a [[John 3:16]] link.", ref: "John 3:16", tags: ["grace"], folder_id: folder.id });
run("old", "note.create", { title: "A second note", body: "Plain." });
const sermon = run("old", "document.create", { kind: "sermon", title: "Upgrade sermon", passage: "John 3:16", body: "# One\n\nThe outline." });
run("old", "highlight.create", { ref: "John 3:16", style: "green" });
run("old", "collection.create", { name: "Kept books" });

// What can be read back, asked the same way of both.
const questions = [
  ["bible.modules", {}],
  ["bible.read", { module: "upg", ref: "John 3" }],
  ["library.items", {}],
  ["note.list", {}],
  ["note.get", { id: note.id }],
  ["note.tags", {}],
  ["folder.list", {}],
  ["document.list", {}],
  ["document.get", { id: sermon.id }],
  ["highlight.list", {}],
  ["collection.list", {}],
];
const before = questions.map(([c, p]) => run("old", c, p));
const after = questions.map(([c, p]) => run("new", c, p));

// kept says what the old answer had that the new one lost or changed. New fields are fine.
function kept(was, is, at, lost) {
  if (was === null || typeof was !== "object") { if (was !== is) lost.push(`${at}: was ${JSON.stringify(was)}, is ${JSON.stringify(is)}`); return lost; }
  if (is === null || typeof is !== "object") { lost.push(`${at}: gone`); return lost; }
  if (Array.isArray(was) && was.length > is.length) lost.push(`${at}: had ${was.length}, has ${is.length}`);
  for (const [k, v] of Object.entries(was)) kept(v, is[k], `${at}.${k}`, lost);
  return lost;
}
const lost = questions.flatMap(([c], i) => kept(before[i], after[i], c, []));
rmSync(work, { recursive: true, force: true });
assert.deepEqual(lost, [], `Updating from ${tag} changed or lost:\n${lost.join("\n")}`);
console.log(`Updating from ${tag} keeps everything (${questions.length} things read back).`);
