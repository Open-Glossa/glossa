// The church calendar of the Book of Common Prayer (1928), for the days that have their own Epistle and Gospel.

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
