// The church calendar of the Book of Common Prayer (1979), as its daily office lectionary is laid out: by week
// and weekday, in a two-year cycle.

import { Day, day, dayKeys, easter, parse, format, weekday, adventSunday, sundayNear } from "./calendar";

// A key, and which of its services ("/1" and so on) a date takes; all of them when none are named.
export interface Kept { key: string; services?: number[] }

const WEEKDAYS = ["sun", "mon", "tue", "wed", "thu", "fri", "sat"];
const year = (t: Day): number => +format(t).slice(0, 4);

// Year One begins on the Advent Sunday before an odd-numbered year.
export function officeYear(t: Day): "one" | "two" {
  const y = t < adventSunday(year(t)) ? year(t) - 1 : year(t);
  return y % 2 === 0 ? "one" : "two";
}

// The week a date falls in, as the lectionary names it, or "" for the days it lists by date instead.
function weekKey(t: Day): string {
  const y = year(t), e = easter(y), advent = adventSunday(y), w = weekday(t), sunday = t - w;
  if (t >= day(y, 12, 24)) return w === 0 && t > day(y, 12, 25) ? "christmas-1" : "";
  if (t >= advent) return `advent-${Math.floor((t - advent) / 7) + 1}`;
  if (t <= day(y, 1, 5)) return w === 0 && t > day(y, 1, 1) ? "christmas-2" : "";
  // The first Sunday after the Epiphany.
  const first = day(y, 1, 6) + 7 - weekday(day(y, 1, 6));
  if (t < first) return "";
  if (t < e - 49) return `epiphany-${Math.floor((t - first) / 7) + 1}`;
  if (t < e - 46) return "epiphany-last";
  if (t < e - 42) return "ash";
  if (t < e - 7) return `lent-${Math.floor((t - (e - 42)) / 7) + 1}`;
  if (t < e) return "holy-week";
  if (t < e + 7) return "easter";
  if (t < e + 49) return `easter-${Math.floor((t - e) / 7) + 1}`;
  if (t === e + 49) return "pentecost";
  if (t === e + 56) return "trinity";
  // Proper 1 is the week of the Sunday closest to May 11.
  return `proper-${Math.floor((sunday - sundayNear(day(y, 5, 11))) / 7) + 1}`;
}

const FEASTS = [
  "01-18", "01-25", "02-02", "02-24", "03-19", "03-25", "04-25", "05-01", "05-31", "06-11", "06-24", "06-29", "07-22",
  "07-25", "08-06", "08-15", "08-24", "09-14", "09-21", "09-29", "10-18", "10-23", "10-28", "11-01", "11-30", "12-21",
  "12-26", "12-27", "12-28",
];
// The feasts that have readings for the evening before.
const EVES = ["02-02", "03-25", "05-31", "06-24", "08-06", "09-14", "11-01"];
// Feasts of our Lord that are kept even on a Sunday.
const ON_SUNDAY = ["02-02", "08-06"];

// The date each of a year's holy days is kept on. One that gives way to a Sunday or to Ash Wednesday or
// Ascension moves to the next free day, and one in Holy Week or Easter Week to the week after.
function feastDates(y: number): Map<Day, string> {
  const e = easter(y), out = new Map<Day, string>();
  const taken = (t: Day, own: string) =>
    (weekday(t) === 0 && !ON_SUNDAY.includes(own)) || (t >= e - 7 && t <= e + 7) || t === e - 46 || t === e + 39 || out.has(t);
  for (const date of FEASTS) {
    let t = parse(`${y}-${date}`);
    if (t >= e - 7 && t <= e + 7) t = e + 8;
    while (taken(t, date)) t++;
    out.set(t, date);
  }
  return out;
}

export function officeKeys(t: Day): Kept[] {
  const y = year(t), date = format(t).slice(5), w = weekday(t), week = weekKey(t), feasts = feastDates(y);
  // Holy Name and Epiphany are listed by date with the days around them.
  const byDate = !week && !["12-26", "12-27", "12-28"].includes(date);
  const base = week ? `${week}-${WEEKDAYS[w]}` : byDate ? date : "";

  const feast = feasts.get(t);
  let kept: Kept[] = feast ? [{ key: `holy-${feast}` }] : base ? [{ key: base }] : [];
  // Christmas Eve, New Year's Eve and the eve of the Epiphany on a Sunday: the Sunday, then the eve's evening.
  if (w === 0 && (date === "12-24" || date === "12-31" || date === "01-05")) {
    const sunday = date === "12-24" ? "advent-4-sun" : date === "12-31" ? "christmas-1-sun" : "christmas-2-sun";
    kept = [{ key: sunday, services: [1, 3] }, { key: date, services: [2] }];
  } else if (date === "12-24") kept = [{ key: date }];

  // The evening before a feast, Trinity Sunday, or the First Sunday after the Epiphany.
  const next = feasts.get(t + 1);
  const eve = next && EVES.includes(next) ? `holy-${format(parse(`${y}-${next}`) - 1).slice(5)}`
    : t === easter(y) + 55 ? "trinity-eve"
    : w === 6 && date > "01-06" && date < "01-13" ? "epiphany-1-eve" : "";
  if (eve) kept = [...kept.map((k) => ({ ...k, services: (k.services ?? [1, 2, 3]).filter((n) => n !== 2) })), { key: eve, services: [2] }];

  if (w === 4 && date >= "11-22" && date <= "11-28" && date.startsWith("11")) return [{ key: "thanksgiving" }];
  return kept;
}

// Holy days of the Sunday lectionary that the daily office does not list by itself, on their own dates.
const FIXED = ["01-01", "01-06", "07-04"];

// sundayKeys names what a date keeps in the three-year lectionary of Sundays and holy days. Its Sundays and
// moveable days are named as the 2019 book's are, and its holy days by date ("holy-11-30").
export function sundayKeys(t: Day): Kept[] {
  const date = format(t).slice(5);
  const feast = FIXED.includes(date) ? date : feastDates(year(t)).get(t);
  const names = dayKeys(t);
  // The 2019 calendar's own holy days and dates are left out, and it has no Second Sunday before Lent.
  const moved = weekday(t) === 0 ? names[0] : names[0].includes("-of-") || ["ash-wednesday", "maundy-thursday", "good-friday", "holy-saturday", "ascension"].includes(names[0]) ? names[0] : "";
  let main = moved === "epiphany-second-last" ? `epiphany-${Math.floor((t - day(year(t), 1, 7)) / 7) + 1}` : moved;
  // Christmas Day, the Holy Name and the Epiphany take a Sunday's place.
  if (["christmas-day", "holy-name", "epiphany"].includes(main)) main = "";
  const keys: Kept[] = [];
  if (date === "12-25") keys.push({ key: "christmas-day" });
  else if (main && !(feast && (feast === "02-02" || feast === "08-06" || FIXED.includes(feast)) && weekday(t) === 0)) keys.push({ key: main });
  if (feast) keys.push({ key: `holy-${feast}` });
  if (names.includes("thanksgiving-day")) keys.push({ key: "thanksgiving" });
  return keys;
}
