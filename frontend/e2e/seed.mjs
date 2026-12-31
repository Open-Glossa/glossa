// Makes the library that `npm run e2e` copies (GLOSSA_E2E_SOURCE), from openly licensed texts downloaded from their
// real sources, so the real-app tests run on any machine, GitHub's included, and not only on a PC that has one.
//
//   node e2e/seed.mjs <folder>       does nothing for a text the folder already has

import { execFileSync } from "node:child_process";
import { mkdirSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const repo = resolve(dirname(fileURLToPath(import.meta.url)), "..", "..");
const folder = resolve(process.argv[2] ?? "");
if (!process.argv[2]) throw new Error("Say which folder to make the test library in.");
mkdirSync(folder, { recursive: true });

const cli = join(tmpdir(), process.platform === "win32" ? "glossa-seed.exe" : "glossa-seed");
execFileSync("go", ["build", "-o", cli, "./cmd/glossa"], { cwd: repo, stdio: "inherit" });
const run = (command, ...params) => JSON.parse(execFileSync(cli, ["-library", join(folder, "library.db"), "run", command, ...params], { encoding: "utf8", maxBuffer: 1 << 28 }));

// The Bibles the checks open: two English translations. Not the STEPBible Greek and Hebrew: the interlinear checks
// write small ones of their own, and one checks what a library without them says.
const TEXTS = [["helloao", "BSB"], ["ebible", "eng-kjv2006"]];
const have = () => new Set(run("bible.modules").map((m) => m.id));
if (TEXTS.some(([, item]) => !have().has(item.toLowerCase()))) {
  run("bible.sources", "enable=true", "refresh=true");
  for (const [source, item] of TEXTS) {
    if (have().has(item.toLowerCase())) continue;
    console.log(`Downloading ${item}`);
    run("bible.get", `source=${source}`, `item=${item}`, "accept_licence=true");
  }
}
console.log(`Test library in ${folder}: ${[...have()].join(", ")}`);
