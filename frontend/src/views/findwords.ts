// Looking up the Greek and Hebrew words behind what was typed, for the Search page and the quick search box.

import { run } from "../api";
import type { Word } from "./grammarsearch";

export interface LexEntry { kind: string; strong?: string; lemma?: string; transliteration?: string; gloss?: string }

// findWords takes a Greek or Hebrew word, a Strong's number, or an English word or transliteration.
export async function findWords(q: string, most: number) {
  const by = /^[GH]\d+[a-z]?$/i.test(q) ? { strong: q } : /[\p{Script=Greek}\p{Script=Hebrew}]/u.test(q) ? { word: q } : { english: q };
  const entries = await run<LexEntry[]>("lexicon.lookup", { ...by, limit: most }).catch(() => [] as LexEntry[]);
  const seen = new Map<string, Word>();
  for (const e of entries) {
    const number = e.strong?.replace(/[A-Za-z]$/, "");
    if (e.kind === "lexicon" && number && !seen.has(number)) {
      seen.set(number, { strong: number, lemma: e.lemma || q, translit: e.transliteration ?? "", gloss: e.gloss ?? "" });
    }
  }
  // Nearest first from each language in turn, so a short list has both.
  const greek = [...seen.values()].filter((w) => w.strong.startsWith("G"));
  const hebrew = [...seen.values()].filter((w) => w.strong.startsWith("H"));
  const nearest = Array.from({ length: Math.max(greek.length, hebrew.length) }, (_, i) => [greek[i], hebrew[i]])
    .flat().filter((w) => !!w).slice(0, most);
  const words = await Promise.all(nearest.map(async (w) => ({ ...w,
    times: await run<{ occurrences: number }>("word.study", { strong: w.strong, limit: 1 }).then((r) => r.occurrences, () => null) })));
  return words.sort((a, b) => (b.times ?? 0) - (a.times ?? 0));
}

// onePerLanguage picks the two words shown under All: the most used Greek and Hebrew, or the two most used.
export function onePerLanguage<T extends Word & { times: number | null }>(words: T[]): T[] {
  const hebrew = words.find((w) => w.strong.startsWith("H") && w.times);
  const greek = words.find((w) => w.strong.startsWith("G") && w.times);
  return greek && hebrew ? [greek, hebrew] : words.slice(0, 2);
}
