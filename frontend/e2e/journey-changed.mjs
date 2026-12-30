// Which journey screenshots changed since another run: the ones to look at before a release (docs/releasing.md).
//
//   node frontend/e2e/journey-changed.mjs <screenshots of the last release> <screenshots of this one>
//
// Screens are matched by name without their step number. A screen counts as changed when more than 1 pixel in 500
// differs, so a clock or "Edited 5 min ago" does not.

import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { pathToFileURL } from "node:url";
import { inflateSync } from "node:zlib";

// pixels decodes the PNGs a browser takes: 8 bits a channel, RGB or RGBA, not interlaced.
export function pixels(png) {
  const width = png.readUInt32BE(16), height = png.readUInt32BE(20), channels = png[25] === 6 ? 4 : 3;
  if (png[24] !== 8 || (png[25] !== 2 && png[25] !== 6) || png[28] !== 0) throw new Error("not a screenshot this can read");
  const data = [];
  for (let at = 8; at < png.length; at += 12 + png.readUInt32BE(at)) {
    if (png.toString("latin1", at + 4, at + 8) === "IDAT") data.push(png.subarray(at + 8, at + 8 + png.readUInt32BE(at)));
  }
  const raw = inflateSync(Buffer.concat(data)), row = width * channels, out = Buffer.alloc(row * height);
  for (let y = 0; y < height; y++) {
    const filter = raw[y * (row + 1)];
    for (let x = 0; x < row; x++) {
      const i = y * row + x;
      const a = x < channels ? 0 : out[i - channels], b = y ? out[i - row] : 0, c = y && x >= channels ? out[i - row - channels] : 0;
      let add = 0;
      if (filter === 1) add = a;
      else if (filter === 2) add = b;
      else if (filter === 3) add = (a + b) >> 1;
      else if (filter === 4) {
        const p = a + b - c, pa = Math.abs(p - a), pb = Math.abs(p - b), pc = Math.abs(p - c);
        add = pa <= pb && pa <= pc ? a : pb <= pc ? b : c;
      }
      out[i] = (raw[y * (row + 1) + 1 + x] + add) & 255;
    }
  }
  return { width, height, channels, data: out };
}

// differs says whether two screenshots show something different.
export function differs(one, two) {
  const a = pixels(one), b = pixels(two);
  if (a.width !== b.width || a.height !== b.height || a.channels !== b.channels) return true;
  let n = 0;
  for (let i = 0; i < a.data.length; i += a.channels) {
    if (Math.abs(a.data[i] - b.data[i]) + Math.abs(a.data[i + 1] - b.data[i + 1]) + Math.abs(a.data[i + 2] - b.data[i + 2]) > 24) n++;
  }
  return n > (a.width * a.height) / 500;
}

const screens = (folder) => new Map(readdirSync(folder).filter((f) => f.endsWith(".png")).map((f) => [f.replace(/^\d+-/, ""), join(folder, f)]));

export function compare(before, after) {
  const old = screens(before), now = screens(after), lines = [];
  for (const [name, file] of now) {
    if (!old.has(name)) lines.push(`new      ${file}`);
    else if (differs(readFileSync(old.get(name)), readFileSync(file))) lines.push(`changed  ${file}`);
  }
  for (const [name, file] of old) if (!now.has(name)) lines.push(`gone     ${file}`);
  return { lines, total: now.size };
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const [before, after] = process.argv.slice(2);
  if (!after) {
    console.error("usage: node journey-changed.mjs <screenshots of the last release> <screenshots of this one>");
    process.exit(2);
  }
  const { lines, total } = compare(before, after);
  console.log(lines.join("\n"));
  console.log(`${lines.length} to look at, of ${total} screens.`);
}
