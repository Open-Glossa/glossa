// Lectionaries: the appointed readings, from the lectionary files in a folder the person picks. OpenGlossa shows
// them in reading plans, the Bible and the sermon writer. See ../README.md.

import { dayKeys, format, parse, yearLetter } from "./calendar";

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

// between is the readings of every date from one to another: often one service a date, sometimes several.
function between(f: File, from: string, to: string) {
  const days: { date: string; name: string; readings: string[] }[] = [];
  for (let t = parse(from); t <= parse(to); t++) {
    for (const key of dayKeys(t)) {
      // A day with more than one service has "/1", "/2" and so on after its name.
      for (const k of [key, ...[1, 2, 3, 4, 5].map((n) => `${key}/${n}`)]) {
        const e = f.days[k];
        const readings = e && (e.all ?? e[yearLetter(t)]);
        if (readings?.length) days.push({ date: format(t), name: e.name, readings });
      }
    }
  }
  return days;
}

// shown is where the person wants the readings; every place starts on.
async function shown() {
  const on = async (key: string) => (await glossa.settings.get(key)) !== false;
  return { plans: await on("plans"), reader: await on("reader"), sermons: await on("sermons") };
}

glossa.register({
  async lectionary(call) {
    if (call.type === "sources") return { ...(await files()), show: await shown() };
    return { days: between(await load(call.source), call.from, call.to) };
  },
  async status() {
    const { sources, problem } = await files();
    if (problem) return [{ text: problem, tone: "problem" as const }];
    return sources.length
      ? [{ text: `${sources.length === 1 ? "1 lectionary" : `${sources.length} lectionaries`}. Start a reading plan to follow one.`, tone: "ok" as const }]
      : [{ text: "Choose a folder that holds a lectionary file.", tone: "warn" as const }];
  },
});
