// Lectionaries: pick a date, see its appointed readings, start a sermon with them. The readings come from the
// lectionary files in a folder the person picks. See ../README.md.

import { dayKeys, format, parse, weekday, yearLetter } from "./calendar";
import { passages } from "./passages";

interface Entry { name: string; A?: string[]; B?: string[]; C?: string[]; all?: string[] }
interface File { format: string; calendar: string; name: string; days: Record<string, Entry> }
interface Service { name: string; readings: string[] }

function plain(message: string): Error {
  return Object.assign(new Error(message), { plain: true });
}

const clip = (s: string, max: number): string => (s.length > max ? `${s.slice(0, max - 1)}…` : s);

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

// services is what a date keeps in a file: often one service, sometimes several.
function services(f: File, date: string): Service[] {
  const t = parse(date);
  const out: Service[] = [];
  for (const key of dayKeys(t)) {
    // A day with more than one service has "/1", "/2" and so on after its name.
    for (const k of [key, ...[1, 2, 3, 4, 5].map((n) => `${key}/${n}`)]) {
      const e = f.days[k];
      const readings = e && (e.all ?? e[yearLetter(t)]);
      if (readings?.length) out.push({ name: e.name, readings });
    }
  }
  return out;
}

// Sermons are written ahead, so the date box starts at the coming Sunday.
function comingSunday(): string {
  const now = new Date();
  const today = parse(`${now.getFullYear()}-${String(now.getMonth() + 1).padStart(2, "0")}-${String(now.getDate()).padStart(2, "0")}`);
  return format(today + ((7 - weekday(today)) % 7));
}

const long = (date: string): string => {
  const d = new Date(`${date}T12:00:00Z`);
  const month = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
  const days = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
  return `${days[d.getUTCDay()]} ${d.getUTCDate()} ${month[d.getUTCMonth()]} ${d.getUTCFullYear()}`;
};

// choose asks for a date (and the lectionary, when there are several) until it finds one with readings.
async function choose(sources: { id: string; name: string }[]): Promise<{ date: string; found: Service[] } | null> {
  let date = comingSunday();
  let source = sources[0].id;
  let intro: string | undefined;
  for (;;) {
    const fields: DialogField[] = [{ id: "date", type: "date", label: "Date", default: date }];
    if (sources.length > 1) {
      fields.push({ id: "source", type: "select", label: "Lectionary", default: source,
        options: sources.map((s) => ({ value: s.id, label: clip(s.name, 60) })) });
    }
    const a = await glossa.ui.dialog({ title: "Lectionary readings", intro, fields, ok: "Show readings", cancel: "Close" });
    if (!a) return null;
    source = String(a.source ?? source);
    if (!a.date) {
      intro = "Choose a date.";
      continue;
    }
    date = String(a.date);
    const found = services(await load(source), date);
    if (found.length) return { date, found };
    intro = `No readings are listed for ${long(date)}. Choose another date.`;
  }
}

async function start(date: string, service: Service, chosen: string[]): Promise<void> {
  const wanted = chosen.map((r) => ({ reading: r, refs: passages(r) }));
  const all = wanted.flatMap((w) => w.refs);
  const read = all.length ? await glossa.items.passages(all) : [];
  let i = 0;
  const missed: string[] = [];
  const attach: string[] = [];
  for (const w of wanted) {
    const mine = read.slice(i, (i += w.refs.length));
    if (!mine.length || mine.includes("")) missed.push(w.reading);
    else attach.push(...mine);
  }
  const sermon = await glossa.items.create("sermon", {
    docKind: "sermon", title: service.name, preachedOn: date, passages: attach,
  });
  if (missed.length) glossa.ui.notice(clip(`Add these passages yourself: ${missed.join("; ")}.`, 200));
  try {
    await glossa.ui.open({ kind: "sermon", id: sermon.id });
  } catch {
    glossa.ui.notice("The sermon is in your list under Sermons.");
  }
}

async function find(): Promise<void> {
  const { sources, problem } = await files();
  if (!sources.length) {
    glossa.ui.notice(clip(problem ?? "Choose a folder that holds a lectionary file, in the Lectionaries plugin's settings.", 200));
    return;
  }
  const picked = await choose(sources);
  if (!picked) return;
  const { date, found } = picked;
  let service = found[0];
  if (found.length > 1) {
    const a = await glossa.ui.dialog({
      title: "Which service?", intro: long(date), ok: "Show readings", cancel: "Close",
      fields: [{ id: "service", type: "select", label: "Service",
        options: found.map((s, n) => ({ value: String(n), label: clip(s.name, 60) })) }],
    });
    if (!a) return;
    service = found[Number(a.service)];
  }
  // A form holds twelve boxes. A longer service, such as the Easter vigil, goes into the sermon whole.
  const boxes = service.readings.length <= 12;
  const a = await glossa.ui.dialog({
    title: clip(service.name, 60), ok: "Start sermon", cancel: "Close",
    intro: boxes ? long(date) : clip(`${long(date)}. ${service.readings.join("; ")}`, 300),
    fields: boxes
      ? service.readings.map((r, n) => ({ id: `r${n}`, type: "checkbox" as const, label: clip(r, 60), default: true }))
      : [{ id: "all", type: "checkbox", label: "Attach all the readings", default: true }],
  });
  if (!a) return;
  await start(date, service, service.readings.filter((_, n) => (boxes ? a[`r${n}`] : a.all)));
}

glossa.register({
  async menu() {
    await find();
  },
  async status() {
    const { sources, problem } = await files();
    if (problem) return [{ text: problem, tone: "problem" as const }];
    return sources.length
      ? [{ text: `${sources.length === 1 ? "1 lectionary" : `${sources.length} lectionaries`}. Choose From the lectionary in the New menu under Sermons.`, tone: "ok" as const }]
      : [{ text: "Choose a folder that holds a lectionary file.", tone: "warn" as const }];
  },
});
