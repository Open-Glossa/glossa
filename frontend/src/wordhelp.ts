// The Greek and Hebrew behind a word, for the Bibles offered at first start: the word data a plain Berean Standard or
// King James from the Free Use Bible API lacks (bible.words), and two short dictionaries to say what a word means.

import { Module, run } from "./api";
import { biblesChanged } from "./bibles";
import { inWebApp } from "./phone";

// plainCopy names the Free Use Bible API translation a module is a copy of without word data, or "".
export function plainCopy(m: { source?: string; tagged?: boolean } | undefined): "BSB" | "eng_kjv" | "" {
  // Not in the web version: there, bible.words runs for many minutes and the page cannot read a verse meanwhile.
  if (!m || m.tagged || inWebApp()) return "";
  return (/bible\.helloao\.org\/api\/(BSB|eng_kjv)\/$/.exec(m.source ?? "")?.[1] as "BSB" | "eng_kjv" | undefined) ?? "";
}

// canTagKJV says whether eBible.org, which has the King James with Strong's numbers, can be read from here: a web
// page may not (internal/bible/repos/reach_js.go).
export async function canTagKJV(): Promise<boolean> {
  const r = await run<{ sources?: { id: string }[] }>("bible.sources");
  return !!r?.sources?.some((s) => s.id === "ebible");
}

const DICTIONARIES = ["TBESG", "TBESH"]; // STEPBible's brief Greek and Hebrew dictionaries

// addDictionaries installs those of the two dictionaries that are missing.
export async function addDictionaries(): Promise<void> {
  const have = await run<Module[]>("bible.modules", { kind: "all" }); // Bibles alone by default
  for (const item of DICTIONARIES) {
    if (have.some((m) => m.source?.endsWith(`#${item}`))) continue;
    await run("bible.get", { source: "stepbible", item, accept_licence: true });
  }
}

// addGreekHebrew gives each plain copy its words, then gets the dictionaries. say is told how far it is.
export async function addGreekHebrew(modules: Module[], say: (text: string) => void): Promise<void> {
  if (inWebApp()) return;
  await run("bible.sources", { enable: true });
  for (const m of modules) {
    const item = plainCopy(m);
    if (!item || (item === "eng_kjv" && !(await canTagKJV()))) continue;
    const label = `Adding Greek and Hebrew to ${m.abbreviation || m.name}`;
    say(`${label}…`);
    const poll = window.setInterval(async () => {
      const ps = await run<{ source: string; item: string; phase: string; done: number; total: number }[]>("bible.progress").catch(() => []);
      const p = ps.find((x) => x.source === "helloao" && x.item === item);
      if (p?.phase === "words" && p.total > 0) say(`${label}… ${Math.min(100, Math.round((100 * p.done) / p.total))}%`);
    }, 400);
    try {
      await run("bible.words", { module: m.id });
    } finally {
      clearInterval(poll);
    }
    await biblesChanged();
  }
  say("Adding Greek and Hebrew dictionaries…");
  await addDictionaries();
}
