// The church calendar of the Book of Common Prayer (1928): the days that have their own Epistle and Gospel, and
// the weeks and dates of the daily psalms and lessons.

import { Day, day, easter, parse, format, weekday, adventSunday } from "./calendar";

// Days reckoned from Easter, by their distance from it.
const MOVEABLE: Record<number, string> = {
  [-63]: "septuagesima", [-56]: "sexagesima", [-49]: "quinquagesima", [-46]: "ash-wednesday",
  [-42]: "lent-1", [-35]: "lent-2", [-28]: "lent-3", [-21]: "lent-4", [-14]: "lent-5",
  [-7]: "palm-sunday", [-6]: "monday-before-easter", [-5]: "tuesday-before-easter", [-4]: "wednesday-before-easter",
  [-3]: "maundy-thursday", [-2]: "good-friday", [-1]: "easter-even", [0]: "easter-day",
  [1]: "easter-monday", [2]: "easter-tuesday", [7]: "after-easter-1", [14]: "after-easter-2",
  [21]: "after-easter-3", [28]: "after-easter-4", [35]: "after-easter-5", [39]: "ascension",
  [42]: "after-ascension", [49]: "whitsunday", [50]: "whit-monday", [51]: "whit-tuesday", [56]: "trinity",
};

const FEASTS: [string, string][] = [
  ["01-01", "circumcision"], ["01-06", "epiphany"], ["01-25", "conversion-of-paul"], ["02-02", "purification"],
  ["02-24", "matthias"], ["03-25", "annunciation"], ["04-25", "mark"], ["05-01", "philip-and-james"],
  ["06-11", "barnabas"], ["06-24", "john-baptist"], ["06-29", "peter"], ["07-04", "independence-day"],
  ["07-25", "james"], ["08-06", "transfiguration"], ["08-24", "bartholomew"], ["09-21", "matthew"],
  ["09-29", "michael-and-all-angels"], ["10-18", "luke"], ["10-28", "simon-and-jude"], ["11-01", "all-saints"],
  ["11-30", "andrew"], ["12-21", "thomas"], ["12-25", "christmas-day"], ["12-26", "stephen"], ["12-27", "john"],
  ["12-28", "holy-innocents"],
];

const year = (t: Day): number => +format(t).slice(0, 4);

// A holy day in Holy Week or Easter Week moves to the days after it.
function feastDates(y: number): Map<Day, string> {
  const e = easter(y), out = new Map<Day, string>();
  let next = e + 8;
  for (const [date, key] of FEASTS) {
    let t = parse(`${y}-${date}`);
    if (t >= e - 7 && t <= e + 6) t = next++;
    out.set(t, key);
  }
  return out;
}

function sundayKey(t: Day): string {
  const y = year(t), e = easter(y), advent = adventSunday(y);
  if (t >= day(y, 12, 25)) return t === day(y, 12, 25) ? "" : "christmas-1";
  if (t >= advent) return `advent-${Math.floor((t - advent) / 7) + 1}`;
  if (t <= day(y, 1, 6)) return t > day(y, 1, 1) && t < day(y, 1, 6) ? "christmas-2" : "";
  if (t < e - 63) return `epiphany-${Math.floor((t - day(y, 1, 7)) / 7) + 1}`;
  if (t <= e + 56) return "";
  if (t === advent - 7) return "before-advent";
  const n = (t - (e + 56)) / 7;
  if (n <= 24) return `trinity-${n}`;
  // Past the twenty-fourth, the Sundays left out after the Epiphany are taken up, ending with the sixth.
  const extra = (advent - 7 - (e + 56)) / 7 - 1 - 24;
  return `epiphany-${6 - extra + (n - 24)}`;
}

export function keys1928(t: Day): string[] {
  const y = year(t), keys: string[] = [];
  const moved = MOVEABLE[t - easter(y)];
  if (moved) keys.push(moved);
  else if (weekday(t) === 0) {
    const s = sundayKey(t);
    if (s) keys.push(s);
  }
  const feast = feastDates(y).get(t);
  if (feast) keys.push(feast);
  let thursday = day(y, 11, 1);
  while (weekday(thursday) !== 4) thursday++;
  if (t === thursday + 21) keys.push("thanksgiving-day");
  return keys;
}

const WEEKDAYS = ["sunday", "monday", "tuesday", "wednesday", "thursday", "friday", "saturday"];

// The week of the daily lessons that a Sunday begins. A Sunday from December 25 to January 1, or on the
// Epiphany, may begin none.
function week(s: Day): string {
  const y = year(s), e = easter(y), advent = adventSunday(y);
  if (s > day(y, 12, 25)) return "christmas-1";
  if (s === day(y, 12, 25)) return "";
  if (s >= advent) return `advent-${Math.floor((s - advent) / 7) + 1}`;
  if (s <= day(y, 1, 6)) return s > day(y, 1, 1) && s < day(y, 1, 6) ? "christmas-2" : "";
  if (s < e - 63) return `epiphany-${Math.floor((s - day(y, 1, 7)) / 7) + 1}`;
  if (s === e - 63) return "septuagesima";
  if (s === e - 56) return "sexagesima";
  if (s === e - 49) return "quinquagesima";
  if (s < e) return `lent-${7 - (e - s) / 7}`;
  if (s === e) return "easter";
  if (s <= e + 35) return `after-easter-${(s - e) / 7}`;
  if (s === e + 42) return "after-ascension";
  if (s === e + 49) return "whitsunday";
  if (s === e + 56) return "trinity";
  // The last three Sundays before Advent have their own lessons, however many weeks after Trinity it is.
  if (advent - s <= 21) return `before-advent-${(advent - s) / 7}`;
  return `trinity-${(s - (e + 56)) / 7}`;
}

const date = (key: string): string | undefined => FEASTS.find(([, k]) => k === key)?.[0];

// officeKeys1928 names the entries of the daily lessons that a date has: those of its week or its date, those
// of a holy day, and the evening before a holy day.
export function officeKeys1928(t: Day): string[] {
  const y = year(t), md = format(t).slice(5), sunday = t - weekday(t), out: string[] = [];
  const both = (key: string) => out.push(`${key}-morning`, `${key}-evening`);
  // From Christmas Eve to the First Sunday after the Epiphany many days are listed by date.
  const fixed = md === "12-24" || (md >= "12-25" && md <= "12-28") || md === "01-01" || md === "01-06";
  const between = weekday(t) !== 0 &&
    (md >= "12-29" || md <= "01-05" || (md <= "01-12" && sunday <= day(year(sunday), 1, 6)));
  if (fixed || between) both(md);
  if (weekday(t) === 0 || !(fixed || between)) {
    const w = week(sunday);
    if (w) both(`${w}-${WEEKDAYS[weekday(t)]}`);
  }
  // These days have their own table. Christmas and the others above are listed by date.
  const feast = feastDates(y).get(t);
  if (feast) both(`holy-${date(feast)}`);
  let thursday = day(y, 11, 1);
  while (weekday(thursday) !== 4) thursday++;
  if (t === thursday + 21) both("holy-thanksgiving");
  const next = feastDates(year(t + 1)).get(t + 1);
  if (next && date(next)) out.push(`eve-${date(next)}`);
  return out;
}
