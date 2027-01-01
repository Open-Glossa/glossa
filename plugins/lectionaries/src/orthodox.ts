// The Orthodox daily readings in Slavic use: the Epistle and Gospel of the Liturgy and, where appointed, the Old
// Testament readings. The church year is worked out as brianglass/orthocal-python (MIT) does it, and the tables in
// data/orthodox.json are made from its fixtures.
//
// A "pdist" is a distance in days from Pascha, which places almost everything in the year. Fixed feasts fall on a
// date of the church's calendar: the civil one ("new") or the Julian one ("old"), thirteen days behind from 1900
// to 2099.

import { Day, day, format, weekday } from "./calendar";
import table from "./data/orthodox.json";

type Row = (number | string)[]; // order, "E" "G" "V" or "H", index in refs, and 1 for the departed
const paschal: Record<string, Row[]> = table.paschal, fixed: Record<string, Row[]> = table.fixed;
const titles: Record<string, string[]> = table.titles, feasts: Record<string, string[]> = table.feasts;

const JULIAN = 13;

// Pascha as a civil date (Meeus' Julian computus).
export function pascha(y: number): Day {
  const a = y % 4, b = y % 7, c = y % 19;
  const d = (19 * c + 15) % 30, e = (2 * a + 4 * b - d + 34) % 7;
  const n = d + e + 114;
  return day(y, Math.floor(n / 31), (n % 31) + 1) + JULIAN;
}

// Days of the week from a pdist: 0 is Sunday.
const wd = (p: number) => ((p % 7) + 7) % 7;

const satBefore = (p: number) => p - wd(p) - 1;
const sunBefore = (p: number) => p - 7 + ((7 - wd(p)) % 7);
const satAfter = (p: number) => p + 7 - ((wd(p) + 1) % 7);
const sunAfter = (p: number) => p + 7 - wd(p);

// year is everything about the church year that begins at the Pascha of y.
function year(y: number, shift: number) {
  const start = pascha(y);
  const on = (month: number, d: number, of = y) => day(of, month, d) + shift - start;
  const theophany = on(1, 6, y + 1), nativity = on(12, 25), elevation = on(9, 14), annunciation = on(3, 25);
  const forefathers = nativity - 14 + ((7 - wd(nativity)) % 7);
  const lukanJump = 49 + 1 + 7 * 17 - (sunAfter(elevation) + 1);
  const extraSundays = Math.floor((pascha(y + 1) - 84 - (start + sunAfter(theophany))) / 7);

  // Sunday Gospels left unread, which are read between Theophany and the Triodion.
  const reserves: number[] = [];
  const firstLuke = 49 + 7 * 18;
  if (extraSundays > 0) {
    for (let p = forefathers + lukanJump + 7; p <= firstLuke + 7 * 13; p += 7) reserves.push(p);
    const left = extraSundays - reserves.length;
    if (left) for (let p = firstLuke - left * 7; p < firstLuke - 6; p += 7) reserves.push(p);
  }

  // Days that have their feast's readings only.
  const noDaily = new Set([sunBefore(theophany), sunAfter(theophany), theophany - 5, theophany - 1, theophany,
    forefathers, sunBefore(nativity), nativity - 1, nativity, nativity + 1, sunAfter(nativity)]);
  if (satAfter(theophany) === theophany + 1) noDaily.add(theophany + 1);
  if (wd(annunciation) === 6) noDaily.add(annunciation);

  // Floating commemorations, by date: the number is their entry in the table.
  const floats = new Map<number, number>();
  const put = (p: number, n: number) => floats.set(p, n);
  const nearest = (p: number) => (wd(p) < 4 ? p - wd(p) : p + 7 - wd(p));
  put(nearest(on(7, 16)), 1001);
  const october = on(10, 11);
  put(wd(october) ? october + 7 - wd(october) : october, 1002);
  put(on(10, 26) - wd(on(10, 26)) - 1, 1003);
  put(on(11, 1) + 7 - wd(on(11, 1)), 1004);
  put(sunBefore(elevation), 1007);
  put(satAfter(elevation), 1008);
  put(sunAfter(elevation), 1009);
  put(forefathers, 1010);
  put(satAfter(theophany), 1029);
  put(sunAfter(theophany), 1030);
  const martyrs = on(1, 25, y + 1);
  put(nearest(martyrs), 1031);
  if (wd(theophany + 8) !== 6 && wd(theophany + 8) !== 0) put(theophany + 8, 1038);
  if (satBefore(elevation) === on(9, 8)) put(elevation - 1, 1005);
  else put(satBefore(elevation), 1006);

  const eve = nativity - 1;
  if (eve === satBefore(nativity)) {
    put(nativity - 2, 1013); put(sunBefore(nativity), 1012); put(eve, 1015);
  } else if (eve === sunBefore(nativity)) {
    put(nativity - 3, 1013); put(satBefore(nativity), 1011); put(eve, 1016);
  } else {
    put(eve, 1014); put(satBefore(nativity), 1011); put(sunBefore(nativity), 1012);
  }

  const satN = satAfter(nativity), sunN = sunAfter(nativity), satT = satBefore(theophany), sunT = sunBefore(theophany);
  switch (wd(nativity)) {
    case 0: put(satN, 1017); put(nativity + 1, 1020); put(sunT, 1024); put(theophany - 1, 1026); break;
    case 1: put(satN, 1017); put(sunN, 1021); put(theophany - 5, 1023); put(theophany - 1, 1026); break;
    case 2: put(satN, 1019); put(sunN, 1021); put(satT, 1027); put(theophany - 5, 1023); put(theophany - 2, 1025); break;
    case 3: put(satN, 1019); put(sunN, 1021); put(satT, 1022); put(sunT, 1028); put(theophany - 3, 1025); break;
    case 6: put(nativity + 6, 1018); put(sunN, 1021); put(satT, 1022); put(sunT, 1024); put(theophany - 1, 1026); break;
    default: put(satN, 1019); put(sunN, 1021); put(satT, 1022); put(sunT, 1024); put(theophany - 1, 1026);
  }

  switch (wd(annunciation)) {
    case 6: put(annunciation - 1, 1032); put(annunciation, 1033); break;
    case 0: put(annunciation, 1034); break;
    case 1: put(annunciation, 1035); break;
    default: put(annunciation - 1, 1036); put(annunciation, 1037);
  }

  // A minor feast on a weekday of Lent has its Old Testament readings moved to the day before: true marks the day
  // that takes them, false the day that gives them up.
  const paremias = new Map<number, boolean>();
  for (const [month, d] of [[2, 24], [2, 27], [3, 9], [3, 31], [4, 7], [4, 23], [4, 25], [4, 30]]) {
    const p = on(month, d);
    if (p > -44 && p < -7 && wd(p) > 1) {
      paremias.set(p, false);
      paremias.set(p - 1, true);
    }
  }
  return { start, theophany, forefathers, lukanJump, extraSundays, reserves, noDaily, floats, paremias,
    sunAfterElevation: sunAfter(elevation), satBeforeTheophany: satBefore(theophany), next: pascha(y + 1) };
}

// readings is what a date appoints, as one or two services.
export function orthodox(t: Day, old: boolean): { name: string; readings: string[] }[] {
  const shift = old ? JULIAN : 0;
  // The date by the church's calendar.
  const church = format(t - shift), md = church.slice(5);
  let y = +church.slice(0, 4);
  if (t - pascha(y) < -77) y--;
  const c = year(y, shift), p = t - c.start, sunday = weekday(t) === 0;

  // Which day of the cycle the Epistle and Gospel are read from.
  let epistle: number | null = null, gospel: number | null = null;
  if (!c.noDaily.has(p)) {
    if (p === 49 + 29 * 7) epistle = c.forefathers;
    else if (p >= 49 + 32 * 7) epistle = t - c.next;
    else epistle = p;

    const reserve = Math.floor((p - sunAfter(c.theophany)) / 7) - 1;
    if (p === c.sunAfterElevation + 7 + 70) gospel = c.forefathers + c.lukanJump;
    else if (sunday && p > sunAfter(c.theophany) && c.extraSundays > 1 && c.reserves[reserve] !== undefined) gospel = c.reserves[reserve];
    else if (p > c.satBeforeTheophany) gospel = t - c.next;
    else gospel = p > c.sunAfterElevation ? p + c.lukanJump : p;
  }

  const noMemorial = [-36, -29, -22].includes(p) && ["03-09", "03-24", "03-25", "03-26"].includes(md);
  const take = (rows: Row[] | undefined, keep: (source: string) => boolean = () => true) =>
    (rows ?? []).filter((r) => keep(r[1] as string));
  const rows = take(paschal[p], (s) => s !== "E" && s !== "G");
  if (gospel !== null) rows.push(...take(paschal[gospel], (s) => s === "G").filter((r) => !(noMemorial && r[3])));
  if (epistle !== null) rows.push(...take(paschal[epistle], (s) => s === "E").filter((r) => !(noMemorial && r[3])));
  const float = c.floats.get(p);
  if (float) rows.push(...take(paschal[float]));
  if (c.paremias.get(p) === true) rows.push(...take(fixed[format(t - shift + 1).slice(5)], (s) => s === "V"));
  rows.push(...take(fixed[md], (s) => !(s === "V" && c.paremias.get(p) === false)));
  rows.sort((a, b) => (a[0] as number) - (b[0] as number));

  const name = [...(titles[p] ?? []), ...(float ? titles[float] ?? [] : []), ...(feasts[md] ?? [])].join("; ")
    || `${p < 0 ? "Before" : "After"} Pascha`;
  const out: { name: string; readings: string[] }[] = [];
  for (const [sources, label] of [["EG", "Epistle and Gospel"], ["HV", "Old Testament readings"]]) {
    const texts = [...new Set(rows.filter((r) => sources.includes(r[1] as string)).map((r) => table.refs[r[2] as number]))];
    if (texts.length) out.push({ name: `${name}: ${label}`, readings: texts });
  }
  return out;
}

