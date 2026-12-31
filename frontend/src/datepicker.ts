// The app's date picker: a month calendar that drops down from a button, and a box a date can be typed into.
// A plugin gets it from a form's "date" field.

import { button, clear, h } from "./dom";
import { addMonths, isoDate, monthDays } from "./docwords";
import { icon } from "./icons";
import { closePopover, openPopover } from "./popover";

const MONTHS = ["january", "february", "march", "april", "may", "june", "july", "august", "september", "october", "november", "december"];

export function todayISO(): string {
  const now = new Date();
  return isoDate(now.getFullYear(), now.getMonth(), now.getDate());
}

// parseDate reads a typed date as YYYY-MM-DD, or "" when it is not one. It takes "2027-02-14", "14 Feb 2027",
// "February 14, 2027" and "2/14/2027" (day first where the computer writes dates that way). With no year, the
// next such day on or after today is meant.
export function parseDate(text: string, today = todayISO(), dayFirst = localDayFirst()): string {
  const t = text.trim().toLowerCase().replace(/(\d)(st|nd|rd|th)\b/g, "$1")
    .replace(/\b(mon|tue|wed|thu|fri|sat|sun)[a-z]*\b\.?,?/g, "").trim();
  let y: number | undefined, m: number, d: number;
  let r: RegExpExecArray | null;
  if ((r = /^(\d{4})-(\d{1,2})-(\d{1,2})$/.exec(t))) [y, m, d] = [+r[1], +r[2], +r[3]];
  else if ((r = /^(\d{1,2})[/.-](\d{1,2})(?:[/.-](\d{2}|\d{4}))?$/.exec(t))) {
    [d, m] = dayFirst ? [+r[1], +r[2]] : [+r[2], +r[1]];
    if (m > 12 && d <= 12) [d, m] = [m, d];
    if (r[3]) y = +r[3] + (r[3].length === 2 ? 2000 : 0);
  } else {
    const a = /^(\d{1,2})\s+([a-z]+)\.?,?(?:\s+(\d{4}))?$/.exec(t);
    const b = /^([a-z]+)\.?\s+(\d{1,2}),?(?:\s+(\d{4}))?$/.exec(t);
    const word = a?.[2] ?? b?.[1] ?? "";
    const i = word.length >= 3 ? MONTHS.findIndex((n) => n.startsWith(word) || word === "sept" && n === "september") : -1;
    if (i < 0) return "";
    m = i + 1;
    d = +(a?.[1] ?? b![2]);
    const year = a?.[3] ?? b?.[3];
    if (year) y = +year;
  }
  const at = (yy: number) => {
    const x = new Date(yy, m - 1, d);
    return x.getMonth() === m - 1 && x.getDate() === d ? isoDate(yy, m - 1, d) : "";
  };
  if (y !== undefined) return at(y);
  const thisYear = +today.slice(0, 4);
  const near = at(thisYear);
  return near && near >= today ? near : at(thisYear + 1);
}

function localDayFirst(): boolean {
  const parts = new Intl.DateTimeFormat().formatToParts(new Date(2027, 0, 2));
  return parts.findIndex((p) => p.type === "day") < parts.findIndex((p) => p.type === "month");
}

const spoken = (iso: string, weekday?: "long") =>
  new Date(Number(iso.slice(0, 4)), Number(iso.slice(5, 7)) - 1, Number(iso.slice(8, 10)))
    .toLocaleDateString("en-GB", { weekday, day: "numeric", month: "long", year: "numeric" });

export interface DateField {
  el: HTMLElement;
  // value is the date as YYYY-MM-DD, "" when the box is empty, or null when what is typed is not a date (the box says so).
  value(): string | null;
}

export function dateField(id: string, start = ""): DateField {
  const input = h("input", { type: "text", id, autocomplete: "off", placeholder: "14 February 2027", "aria-describedby": `${id}-read` }) as HTMLInputElement;
  const read = h("p", { class: "hint date-read", id: `${id}-read`, "aria-live": "polite" });
  const open = button("", () => calendarPopover(open, { value: parseDate(input.value), onPick: set }),
    { class: "ghost-btn date-open", "aria-label": "Choose from a calendar", "aria-haspopup": "dialog", "aria-expanded": "false" });
  open.append(icon("calendar"));
  // What was understood is said under the box, so a mistyped date is seen before it is used.
  const say = () => {
    const iso = parseDate(input.value);
    const bad = !iso && input.value.trim() !== "";
    read.textContent = iso ? spoken(iso, "long") : bad ? "That is not a date. Try 14 February 2027." : "";
    read.classList.toggle("bad", bad);
    input.setAttribute("aria-invalid", String(bad));
    return iso || (bad ? null : "");
  };
  function set(iso: string) {
    input.value = iso ? spoken(iso) : "";
    input.dispatchEvent(new Event("input", { bubbles: true }));
  }
  input.addEventListener("input", say);
  input.addEventListener("keydown", (e) => {
    if (e.key === "ArrowDown") {
      e.preventDefault();
      open.click();
    }
  });
  set(/^\d{4}-\d{2}-\d{2}$/.test(start) ? start : "");
  return { el: h("div", { class: "date-field" }, h("div", { class: "date-row" }, input, open), read), value: say };
}

export interface CalendarOptions {
  value: string; // YYYY-MM-DD or ""
  noneText?: string; // a link that picks no date; left out, there is none
  onPick(iso: string): void;
}

export function calendarPopover(anchor: HTMLElement, o: CalendarOptions): void {
  const now = new Date();
  const today = todayISO();
  const at = /^(\d{4})-(\d{2})/.exec(o.value);
  let y = at ? Number(at[1]) : now.getFullYear();
  let m = at ? Number(at[2]) - 1 : now.getMonth();
  const title = h("span", { class: "cal-title", "aria-live": "polite" });
  const grid = h("div", { class: "cal-grid", role: "grid" });
  const pick = (iso: string) => {
    closePopover(true);
    o.onPick(iso);
  };
  const draw = () => {
    title.textContent = new Date(y, m, 1).toLocaleDateString("en-GB", { month: "long", year: "numeric" });
    clear(grid, ["S", "M", "T", "W", "T", "F", "S"].map((d, i) => h("span", { class: `cal-dow${i === 0 ? " sun" : ""}`, "aria-hidden": "true" }, d)),
      monthDays(y, m).map((d) => d.day === 0 ? h("span", {}) : button(String(d.day), () => pick(d.iso), {
        class: `cal-day${d.sunday ? " sun" : ""}${d.iso === o.value ? " on" : ""}${d.iso === today ? " today" : ""}`,
        "aria-label": new Date(y, m, d.day).toLocaleDateString("en-GB", { weekday: "long", day: "numeric", month: "long", year: "numeric" }),
        "aria-pressed": String(d.iso === o.value), tabindex: d.iso === (o.value || today) || (d.day === 1 && !grid.querySelector("[tabindex='0']")) ? "0" : "-1",
      })));
  };
  const step = (by: number) => {
    [y, m] = addMonths(y, m, by);
    draw();
  };
  grid.addEventListener("keydown", (e) => {
    const days = [...grid.querySelectorAll<HTMLElement>(".cal-day")];
    const i = days.indexOf(document.activeElement as HTMLElement);
    if (i < 0) return;
    const d = { ArrowLeft: -1, ArrowRight: 1, ArrowUp: -7, ArrowDown: 7 }[e.key];
    if (!d) return;
    e.preventDefault();
    days[Math.min(days.length - 1, Math.max(0, i + d))]?.focus();
  });
  draw();
  const body = h("div", { class: "pop-body cal-pop" },
    h("div", { class: "cal-head" }, title,
      h("span", { class: "cal-nav" },
        button("", () => step(-1), { class: "ghost-btn", "aria-label": "Previous month" }),
        button("", () => step(1), { class: "ghost-btn", "aria-label": "Next month" }))),
    grid,
    h("div", { class: "cal-foot" },
      o.noneText ? button(o.noneText, () => pick(""), { class: "cal-link muted" }) : h("span", {}),
      button("Today", () => pick(today), { class: "cal-link" })));
  const [prevB, nextB] = body.querySelectorAll<HTMLButtonElement>(".cal-nav button");
  prevB.append(icon("prev"));
  nextB.append(icon("next"));
  openPopover(anchor, body, { label: "Choose a date", className: "doc-pop" });
  grid.querySelector<HTMLElement>(".cal-day.on, .cal-day.today")?.focus();
}
