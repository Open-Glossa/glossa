// The church calendar of the 1962 Roman Missal, for its Sundays and greatest feasts.

import { Day, day, easter, format, weekday, adventSunday } from "./calendar";

// Days reckoned from Easter, by their distance from it.
const MOVEABLE: Record<number, string> = {
  [-63]: "septuagesima", [-56]: "sexagesima", [-49]: "quinquagesima", [-46]: "ash-wednesday",
  [-42]: "lent-1", [-35]: "lent-2", [-28]: "lent-3", [-21]: "lent-4", [-14]: "passion-sunday",
  [-7]: "palm-sunday", [-3]: "maundy-thursday", [-2]: "good-friday", [-1]: "holy-saturday", [0]: "easter",
  [7]: "after-easter-1", [14]: "after-easter-2", [21]: "after-easter-3", [28]: "after-easter-4",
  [35]: "after-easter-5", [39]: "ascension", [42]: "after-ascension", [49]: "pentecost", [56]: "trinity",
  [60]: "corpus-christi", [68]: "sacred-heart",
};

const FEASTS: [string, string][] = [
  ["01-01", "circumcision"], ["01-06", "epiphany"], ["02-02", "purification"], ["03-19", "joseph"],
  ["03-25", "annunciation"], ["06-24", "john-baptist"], ["06-29", "peter-and-paul"], ["08-15", "assumption"],
  ["11-01", "all-saints"], ["12-08", "immaculate-conception"], ["12-25", "christmas"],
];

function sundayKey(t: Day, y: number): string {
  const md = format(t).slice(5), e = easter(y), advent = adventSunday(y);
  // Christ the King is kept on the last Sunday of October.
  if (md >= "10-25" && md <= "10-31") return "christ-the-king";
  if (t >= advent) {
    if (t < day(y, 12, 25)) return `advent-${Math.floor((t - advent) / 7) + 1}`;
    return md === "12-25" ? "" : "christmas-sunday";
  }
  // From January 2 to 5 the Sunday is the Holy Name (see keys1962); the Sunday after the Epiphany, the Holy Family.
  if (md <= "01-06") return "";
  if (md <= "01-13") return "holy-family";
  if (t < e - 63) return `epiphany-${Math.floor((t - day(y, 1, 7)) / 7) + 1}`;
  if (t <= e + 56) return "";
  if (t === advent - 7) return "pentecost-last";
  const n = (t - (e + 49)) / 7;
  if (n <= 23) return `pentecost-${n}`;
  // Past the twenty-third, the Sundays left out after the Epiphany are taken up, ending with the sixth.
  return `epiphany-${7 - (advent - 7 - t) / 7}`;
}

export function keys1962(t: Day): string[] {
  const y = +format(t).slice(0, 4), md = format(t).slice(5), e = easter(y), keys: string[] = [];
  const moved = MOVEABLE[t - e];
  if (moved) keys.push(moved);
  else if (weekday(t) === 0) {
    const s = sundayKey(t, y);
    if (s) keys.push(s);
  }
  // The Holy Name is the Sunday from January 2 to 5, or January 2 in a year without one.
  const noSunday = weekday(day(y, 1, 2)) !== 0 && weekday(day(y, 1, 2)) <= 3;
  if ((weekday(t) === 0 && md >= "01-02" && md <= "01-05") || (md === "01-02" && noSunday)) keys.push("holy-name");
  // A March feast in Holy Week or Easter Week moves to the days after Low Sunday.
  let next = e + 8;
  for (const [date, key] of FEASTS) {
    let on = day(y, +date.slice(0, 2), +date.slice(3));
    if (on >= e - 7 && on <= e + 7) on = next++;
    if (on === t) keys.push(key);
  }
  return keys;
}
