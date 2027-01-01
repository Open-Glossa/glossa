// Lectionaries: the appointed readings, from the lectionary files in a folder the person picks. OpenGlossa shows
// them in reading plans, the Bible and the sermon writer. See ../README.md.

import { Day, dayKeys, format, parse, yearLetter } from "./calendar";
import { Kept, officeKeys, officeYear, sundayKeys } from "./calendar1979";
import { keys1928, officeKeys1928 } from "./calendar1928";
import { keys1962 } from "./calendar1962";
import office1928 from "./data/bcp1928-office.json";
import office1979 from "./data/bcp1979-office.json";
import sunday1928 from "./data/bcp1928-sunday.json";
import sunday1979 from "./data/bcp1979-sunday.json";
import sunday2019 from "./data/bcp2019-sunday.json";
import missal1962 from "./data/missal1962.json";
import { orthodox } from "./orthodox";

interface Entry { name: string; A?: string[]; B?: string[]; C?: string[]; one?: string[]; two?: string[]; all?: string[] }
interface File { format: string; calendar: string; name: string; days: Record<string, Entry> }

function plain(message: string): Error {
  return Object.assign(new Error(message), { plain: true });
}

// Each calendar says what a date keeps and which year of its cycle the date is in.
const CALENDARS: Record<string, { keys: (t: Day) => Kept[]; year: (t: Day) => keyof Omit<Entry, "name"> }> = {
  bcp2019: { keys: (t) => dayKeys(t).map((key) => ({ key })), year: yearLetter },
  bcp1979: { keys: officeKeys, year: officeYear },
  "bcp1979-sunday": { keys: sundayKeys, year: yearLetter },
  // One year's readings, so every entry is under "all".
  bcp1928: { keys: (t) => keys1928(t).map((key) => ({ key })), year: () => "all" },
  missal1962: { keys: (t) => keys1962(t).map((key) => ({ key })), year: () => "all" },
  "bcp1928-office": { keys: (t) => officeKeys1928(t).map((key) => ({ key })), year: () => "all" },
};

// The lectionaries that come with the plugin, by id.
const BUILT_IN: Record<string, File> = {
  "built-in/2019-sunday": sunday2019,
  "built-in/1928-sunday": sunday1928,
  "built-in/1928-daily-office": office1928,
  "built-in/1979-daily-office": office1979,
  "built-in/1979-sunday": sunday1979,
  "built-in/1962-missal": missal1962,
};

// The lectionaries that are worked out whole, not looked up in a file.
const WORKED: Record<string, { name: string; on: (t: Day) => { name: string; readings: string[] }[] }> = {
  "built-in/orthodox": { name: "Orthodox daily readings (Slavic use, new calendar)", on: (t) => orthodox(t, false) },
  "built-in/orthodox-old": { name: "Orthodox daily readings (Slavic use, old calendar)", on: (t) => orthodox(t, true) },
};

// load reads one lectionary file, or says why it can't be used.
async function load(path: string): Promise<File> {
  if (BUILT_IN[path]) return BUILT_IN[path];
  let f: File;
  try {
    f = JSON.parse(await glossa.folder.read(path));
  } catch {
    throw plain(`${path} can't be read as a lectionary file.`);
  }
  if (f?.format !== "openglossa-lectionary" || !f.name || !f.days) throw plain(`${path} is not a lectionary file.`);
  if (!CALENDARS[f.calendar]) throw plain(`${path} uses a calendar this version doesn't know.`);
  return f;
}

async function files(): Promise<{ sources: { id: string; name: string }[]; problem?: string }> {
  const sources = [...Object.entries(BUILT_IN), ...Object.entries(WORKED)].map(([id, f]) => ({ id, name: f.name }));
  const info = await glossa.folder.info();
  if (!info.chosen) return { sources };
  if (info.problem) return { sources, problem: info.problem };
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

function worked(on: (t: Day) => { name: string; readings: string[] }[], from: string, to: string) {
  const days: { date: string; name: string; readings: string[] }[] = [];
  for (let t = parse(from); t <= parse(to); t++) days.push(...on(t).map((d) => ({ date: format(t), ...d })));
  return days;
}

// between is the readings of every date from one to another: often one service a date, sometimes several.
function between(f: File, from: string, to: string) {
  const days: { date: string; name: string; readings: string[] }[] = [];
  const calendar = CALENDARS[f.calendar];
  for (let t = parse(from); t <= parse(to); t++) {
    for (const { key, services } of calendar.keys(t)) {
      // A day with more than one service has "/1", "/2" and so on after its name.
      const names = services ? services.map((n) => `${key}/${n}`) : [key, ...[1, 2, 3, 4, 5].map((n) => `${key}/${n}`)];
      for (const k of names) {
        const e = f.days[k];
        const readings = e && (e.all ?? e[calendar.year(t)]);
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
    const own = WORKED[call.source];
    if (own) return { days: worked(own.on, call.from, call.to) };
    return { days: between(await load(call.source), call.from, call.to) };
  },
  async status() {
    const { sources, problem } = await files();
    if (problem) return [{ text: problem, tone: "problem" as const }];
    return [{ text: `${sources.length === 1 ? "1 lectionary" : `${sources.length} lectionaries`}. Start a reading plan to follow one.`, tone: "ok" as const }];
  },
});
