// Lectionaries, which plugins give (ADR 0039): following one as a reading plan, tinting its verses where the Bible
// is read, and adding a date's readings to a sermon. The plugin's settings say which of these show.

import { Ref, run } from "./api";
import { dateField, todayISO } from "./datepicker";
import { button, clear, h } from "./dom";
import { closePopover } from "./popover";
import type { TodayInfo } from "./planwords";

export interface Lectionaries {
  sources: { key: string; name: string }[];
  plans: boolean;
  reader: boolean;
  sermons: boolean;
  problems?: string[];
}

interface Reading { text: string; passages?: Ref[] }
export interface LectionaryDay { date: string; name: string; readings: Reading[] }

const NONE: Lectionaries = { sources: [], plans: false, reader: false, sermons: false };
let kept: { at: number; got: Promise<Lectionaries> } | null = null;

// lectionaries asks what is on offer. One answer serves the next few seconds, so a screen that draws several
// panes asks once.
export function lectionaries(): Promise<Lectionaries> {
  if (!kept || Date.now() - kept.at > 5000) kept = { at: Date.now(), got: run<Lectionaries>("lectionary.sources").catch(() => NONE) };
  return kept.got;
}

const addDays = (iso: string, days: number): string =>
  new Date(Date.UTC(+iso.slice(0, 4), +iso.slice(5, 7) - 1, +iso.slice(8, 10) + days)).toISOString().slice(0, 10);

export const lectionaryDays = (source: string, from: string, to = from) =>
  run<{ days: LectionaryDay[] }>("lectionary.days", { source, from, to }).then((r) => r.days);

// planDays is a year of a lectionary as the days of a plan: each date once, with that date's passages.
// Plans hold only the sixty-six books (numbered 1 to 66), so readings from the Apocrypha are left out and counted.
export async function planDays(source: string, start: string): Promise<{ days: { date: string; refs: string[] }[]; left: number }> {
  const byDate = new Map<string, string[]>();
  let left = 0;
  for (const d of await lectionaryDays(source, start, addDays(start, 364))) {
    const refs = byDate.get(d.date) ?? [];
    for (const p of d.readings.flatMap((r) => r.passages ?? [])) {
      if (p.start >= 67_000_000) left++;
      else if (!refs.includes(p.display)) refs.push(p.display);
    }
    if (refs.length) byDate.set(d.date, refs);
  }
  return { days: [...byDate].map(([date, refs]) => ({ date, refs })), left };
}

export interface Appointed { start: number; end: number; plan: string }

// appointed is the verses to tint: today's readings of each lectionary being followed, or the next ones when they
// come within the week.
export async function appointed(): Promise<Appointed[]> {
  const today = await run<TodayInfo[]>("plan.today").catch(() => [] as TodayInfo[]);
  const followed = today.filter((t) => t.plan.template === "dated");
  if (!followed.length || !(await lectionaries()).reader) return [];
  return followed.flatMap((t) => {
    const day = t.today ?? (t.next && t.next.date <= addDays(t.date, 7) ? t.next : null);
    return (day?.readings ?? []).flatMap((r) => (r.start && r.end ? [{ start: r.start, end: r.end, plan: t.plan.name }] : []));
  });
}

// Sermons are written ahead, so a sermon with no date starts at the coming Sunday.
function comingSunday(): string {
  const today = todayISO();
  return addDays(today, (7 - new Date(`${today}T12:00:00Z`).getUTCDay()) % 7);
}

// The lectionary last followed or looked at, which the sermon writer starts on.
const FOLLOWED = "glossa.lectionary";
export const followLectionary = (key: string): void => localStorage.setItem(FOLLOWED, key);

// readingsDialog picks a date and some of its readings. onAdd gets the chosen passages and the date.
export function readingsDialog(o: { date: string; sources: Lectionaries["sources"]; onAdd(refs: Ref[], date: string): void }): void {
  const dlg = h("dialog", { class: "any-dialog lect-dialog", "aria-labelledby": "lect-title" }) as HTMLDialogElement;
  const date = dateField("lect-date", o.date || comingSunday());
  const source = h("select", { id: "lect-source" }, o.sources.map((s) => h("option", { value: s.key }, s.name))) as HTMLSelectElement;
  const last = localStorage.getItem(FOLLOWED);
  if (o.sources.some((s) => s.key === last)) source.value = last!;
  const list = h("div", { class: "lect-list", "aria-live": "polite" });
  let ticks: { box: HTMLInputElement; refs: Ref[] }[] = [];
  let asked = "";
  const add = button("Add to sermon", () => {
    const refs = ticks.filter((t) => t.box.checked).flatMap((t) => t.refs);
    const day = date.value() || "";
    dlg.close();
    if (refs.length) o.onAdd(refs, day);
  }, { class: "primary" });
  const show = async () => {
    const day = date.value();
    const want = `${source.value} ${day}`;
    if (want === asked) return;
    asked = want;
    ticks = [];
    add.disabled = true;
    clear(list);
    if (!day) return;
    let days: LectionaryDay[];
    try {
      days = await lectionaryDays(source.value, day);
    } catch {
      if (want === asked) clear(list, h("p", { class: "hint" }, "That lectionary can't be read. Check it under Plugins."));
      return;
    }
    if (want !== asked) return; // another date was chosen meanwhile
    clear(list, days.length ? days.map((d) => h("fieldset", { class: "lect-day" }, h("legend", {}, d.name), d.readings.map((r) => {
      const box = h("input", { type: "checkbox" }) as HTMLInputElement;
      const refs = r.passages ?? [];
      box.checked = refs.length > 0;
      box.disabled = refs.length === 0;
      ticks.push({ box, refs });
      return h("label", { class: "lect-reading" }, box, r.text);
    }))) : h("p", { class: "hint" }, "No readings are listed for that date."));
    add.disabled = !ticks.some((t) => !t.box.disabled);
  };
  date.el.addEventListener("input", () => void show());
  source.addEventListener("change", () => {
    followLectionary(source.value);
    void show();
  });
  dlg.addEventListener("close", () => {
    closePopover();
    dlg.remove();
  });
  dlg.append(h("h3", { id: "lect-title" }, "From the lectionary"),
    h("div", { class: "field" }, h("label", { class: "field-label", for: "lect-date" }, "Date"), date.el),
    o.sources.length > 1 ? h("div", { class: "field" }, h("label", { class: "field-label", for: "lect-source" }, "Lectionary"), source) : "",
    list, h("div", { class: "row end" }, button("Close", () => dlg.close()), add));
  document.body.append(dlg);
  dlg.showModal();
  void show();
}
