// Lectionaries: the week's appointed readings, from the lectionary files in a folder the person picks.
// See ../README.md.

import { dayKeys, format, parse, weekday, yearLetter } from "./calendar";

interface Entry { name: string; A?: string[]; B?: string[]; C?: string[]; all?: string[] }
interface File { format: string; calendar: string; name: string; days: Record<string, Entry> }

function plain(message: string): Error {
  return Object.assign(new Error(message), { plain: true });
}

// load reads one lectionary file, or says why it can't be used.
async function load(path: string): Promise<File> {
  let f: File;
  try {
    f = JSON.parse(await glossa.folder.read(path));
  } catch {
    throw plain(`${path} can't be read as a lectionary file.`);
  }
  if (f?.format !== "openglossa-lectionary" || !f.name || !f.days) throw plain(`${path} is not a lectionary file.`);
  if (f.calendar !== "bcp2019") throw plain(`${path} uses a calendar this version doesn't know.`);
  return f;
}

async function files(): Promise<{ sources: { id: string; name: string }[]; problem?: string }> {
  const info = await glossa.folder.info();
  if (!info.chosen) return { sources: [] };
  if (info.problem) return { sources: [], problem: info.problem };
  const sources: { id: string; name: string }[] = [];
  const problems: string[] = [];
  for (const e of await glossa.folder.list("")) {
    if (e.dir || !e.name.toLowerCase().endsWith(".json")) continue;
    try {
      sources.push({ id: e.path, name: (await load(e.path)).name });
    } catch (err) {
      problems.push((err as Error).message);
    }
  }
  return { sources, problem: problems.join(" ") || undefined };
}

// week is Monday to the Sunday on or after the date: every day in it the file has readings for.
function week(f: File, date: string) {
  const asked = parse(date);
  const sunday = asked + ((7 - weekday(asked)) % 7);
  const days: { date: string; name: string; sunday: boolean; readings: string[] }[] = [];
  for (let t = sunday - 6; t <= sunday; t++) {
    for (const key of dayKeys(t)) {
      // A day with more than one service has "/1", "/2" and so on after its name.
      for (const k of [key, ...[1, 2, 3, 4, 5].map((n) => `${key}/${n}`)]) {
        const e = f.days[k];
        const readings = e && (e.all ?? e[yearLetter(t)]);
        if (readings?.length) days.push({ date: format(t), name: e.name, sunday: t === sunday, readings });
      }
    }
  }
  return { label: `Year ${yearLetter(sunday)}`, days };
}

glossa.register({
  async lectionary(call) {
    if (call.type === "sources") return files();
    return week(await load(call.source), call.date);
  },
  async status() {
    const { sources, problem } = await files();
    if (problem) return [{ text: problem, tone: "problem" as const }];
    return sources.length
      ? [{ text: `${sources.length === 1 ? "1 lectionary" : `${sources.length} lectionaries`}. The readings show above your sermons.`, tone: "ok" as const }]
      : [{ text: "Choose a folder that holds a lectionary file.", tone: "warn" as const }];
  },
});
