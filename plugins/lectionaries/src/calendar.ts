// The church calendar of the Book of Common Prayer (2019): what each date keeps and which year of readings it
// is. Only the days are here; which passages go with a day is in a lectionary file.
//
// Dates are whole days counted from 1970-01-01, so there are no time zones to get wrong.

export type Day = number;

const MS = 86400000;
export const day = (y: number, month: number, d: number): Day => Date.UTC(y, month - 1, d) / MS;
export const parse = (iso: string): Day => day(+iso.slice(0, 4), +iso.slice(5, 7), +iso.slice(8, 10));
export const format = (t: Day): string => new Date(t * MS).toISOString().slice(0, 10);
export const weekday = (t: Day): number => new Date(t * MS).getUTCDay(); // 0 is Sunday
const year = (t: Day): number => new Date(t * MS).getUTCFullYear();

export const sundayNear = (t: Day): Day => (weekday(t) > 3 ? t + 7 - weekday(t) : t - weekday(t));

// Easter Day in the Gregorian calendar (the anonymous computus).
export function easter(y: number): Day {
  const q = (n: number, d: number) => Math.floor(n / d);
  const a = y % 19, b = q(y, 100), c = y % 100;
  const h = (19 * a + b - q(b, 4) - q(b - q(b + 8, 25) + 1, 3) + 15) % 30;
  const l = (32 + 2 * (b % 4) + 2 * q(c, 4) - h - (c % 4)) % 7;
  const n = h + l - 7 * q(a + 11 * h + 22 * l, 451) + 114;
  return day(y, q(n, 31), (n % 31) + 1);
}

export const adventSunday = (y: number): Day => sundayNear(day(y, 11, 30));

// A church year starts on Advent Sunday.
export function yearLetter(t: Day): "A" | "B" | "C" {
  const y = t < adventSunday(year(t)) ? year(t) - 1 : year(t);
  return (["A", "B", "C"] as const)[y % 3];
}

function sundayKey(s: Day): string {
  const y = year(s), e = easter(y), advent = adventSunday(y), lent1 = e - 42;
  if (s === day(y, 12, 25)) return "christmas-day";
  if (s > day(y, 12, 25)) return "christmas-1";
  if (s >= advent) return `advent-${Math.floor((s - advent) / 7) + 1}`;
  if (s === day(y, 1, 1)) return "holy-name";
  if (s < day(y, 1, 6)) return "christmas-2";
  if (s === day(y, 1, 6)) return "epiphany";
  if (s < lent1) {
    const before = Math.floor((lent1 - s) / 7);
    if (before === 1) return "epiphany-last";
    if (before === 2) return "epiphany-second-last";
    return `epiphany-${Math.floor((s - day(y, 1, 7)) / 7) + 1}`;
  }
  const w = Math.floor((s - e) / 7);
  if (w < -1) return `lent-${w + 7}`;
  if (w === -1) return "palm-sunday";
  if (w === 0) return "easter-day";
  if (w < 7) return `easter-${w + 1}`;
  if (w === 7) return "pentecost";
  if (w === 8) return "trinity";
  // Proper 1 is the Sunday closest to May 11, and each later one is a week on.
  return `proper-${Math.floor((s - sundayNear(day(y, 5, 11))) / 7) + 1}`;
}

// The holy days kept on the same date each year: month, day, key.
const FEASTS: [number, number, string][] = [
  [1, 1, "holy-name"], [1, 6, "epiphany"], [1, 18, "confession-of-peter"], [1, 25, "conversion-of-paul"],
  [2, 2, "presentation"], [2, 24, "matthias"], [3, 19, "joseph"], [3, 25, "annunciation"], [4, 25, "mark"],
  [5, 1, "philip-and-james"], [5, 31, "visitation"], [6, 11, "barnabas"], [6, 24, "nativity-of-john-the-baptist"],
  [6, 29, "peter-and-paul"], [7, 1, "canada-day"], [7, 4, "independence-day"], [7, 22, "mary-magdalene"], [7, 25, "james"],
  [8, 6, "transfiguration"], [8, 15, "mary"], [8, 24, "bartholomew"], [9, 14, "holy-cross"], [9, 21, "matthew"],
  [9, 29, "michael-and-all-angels"], [10, 18, "luke"], [10, 23, "james-of-jerusalem"], [10, 28, "simon-and-jude"],
  [11, 1, "all-saints"], [11, 11, "remembrance-day"], [11, 30, "andrew"], [12, 21, "thomas"], [12, 25, "christmas-day"], [12, 26, "stephen"],
  [12, 27, "john"], [12, 28, "holy-innocents"],
];

// The dates a year's holy days are kept on. One falling from Palm Sunday to the Second Sunday of Easter moves
// to the days after it, and one on a Sunday of Advent, Lent or Easter moves to the Monday.
function feastDates(y: number): Map<Day, string[]> {
  const e = easter(y), out = new Map<Day, string[]>();
  const add = (t: Day, key: string) => out.set(t, [...(out.get(t) ?? []), key]);
  let next = e + 8;
  for (const [month, d, key] of FEASTS) {
    let t = day(y, month, d);
    if (t >= e - 7 && t <= e + 7) t = next++;
    else if (weekday(t) === 0 && ((t >= adventSunday(y) && t < day(y, 12, 25)) || (t >= e - 46 && t <= e + 49))) t++;
    add(t, key);
  }
  let thursday = day(y, 11, 1);
  while (weekday(thursday) !== 4) thursday++;
  add(thursday + 21, "thanksgiving-day");
  // The last Monday of May.
  add(day(y, 5, 31) - ((weekday(day(y, 5, 31)) + 6) % 7), "memorial-day");
  return out;
}

// Weekdays reckoned from Easter, by their distance from it.
const MOVEABLE: Record<number, string> = {
  [-46]: "ash-wednesday", [-6]: "monday-of-holy-week", [-5]: "tuesday-of-holy-week", [-4]: "wednesday-of-holy-week",
  [-3]: "maundy-thursday", [-2]: "good-friday", [-1]: "holy-saturday", [1]: "monday-of-easter-week",
  [2]: "tuesday-of-easter-week", [3]: "wednesday-of-easter-week", [4]: "thursday-of-easter-week",
  [5]: "friday-of-easter-week", [6]: "saturday-of-easter-week", [39]: "ascension",
};

// dayKeys names what a date keeps: a Sunday's set, holy days and the moveable weekdays.
export function dayKeys(t: Day): string[] {
  const keys: string[] = [];
  const d = new Date(t * MS);
  if (weekday(t) === 0) {
    keys.push(sundayKey(t));
    // All Saints may also be kept on the Sunday after November 1.
    if (d.getUTCMonth() === 10 && d.getUTCDate() > 1 && d.getUTCDate() <= 8) keys.push("all-saints");
  } else {
    const moved = MOVEABLE[t - easter(year(t))];
    if (moved) keys.push(moved);
  }
  for (const k of feastDates(year(t)).get(t) ?? []) if (!keys.includes(k)) keys.push(k);
  // Daily readings are listed by month and day, such as "01-09".
  keys.push(format(t).slice(5));
  return keys;
}
