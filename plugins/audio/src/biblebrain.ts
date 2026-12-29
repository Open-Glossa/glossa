// Bible Brain: Faith Comes By Hearing's audio Bibles, with the person's own key.

import { Catalogue, Recording, plain } from "./catalogue";

const API = "https://4.dbt.io/api";
const PAGES = 4;

async function get(key: string, path: string, query: string): Promise<any> {
  // The key goes in a header, so it is never part of an address that could end up in a message or a log.
  const res = await glossa.net.fetch(`${API}${path}?v=4${query}`, { headers: { key } });
  if (res.status === 401 || res.status === 403) throw plain("Bible Brain refused the key, or your key may not use this recording.");
  if (res.status === 404) throw plain("Bible Brain has no recording of this chapter.", "not_found");
  if (!res.ok) throw plain(`Bible Brain answered with an error (${res.status}). Try again later.`);
  try {
    return JSON.parse(res.body);
  } catch {
    throw plain("Bible Brain sent an answer OpenGlossa could not read.");
  }
}

async function savedKey(): Promise<string> {
  const key = await glossa.secret.get();
  if (!key) throw plain("Add your Bible Brain key in Settings, under Audio Bibles.");
  return key;
}

export async function language(): Promise<string> {
  const v = String((await glossa.settings.get("language")) || "").trim().toLowerCase();
  if (v && !/^[a-z]{3}$/.test(v)) throw plain("The language code is three letters, such as eng.");
  return v || "eng";
}

const SIZES: Record<string, string> = { C: "whole Bible", OT: "Old Testament", NT: "New Testament" };
const kind = (f: any): string => f.type || f.set_type_code;

// The player plays plain MP3 files: not the streams, and not the Opus copies some sets also have.
const playable = (f: any): boolean => (kind(f) === "audio" || kind(f) === "audio_drama") && !/opus/i.test(f.id);

function label(bible: any, f: any): string {
  const size = f.size || f.set_size_code;
  const extra = [SIZES[size] || size, kind(f) === "audio_drama" ? "dramatised" : ""].filter(Boolean).join(", ");
  return `${bible.name || bible.vname || bible.abbr}${extra ? ` (${extra})` : ""}`;
}

// Credit lines, asked for once per recording while the plugin runs. The licence asks that they are shown.
const credits = new Map<string, string>();

async function credit(key: string, bible: string, fileset: string): Promise<string> {
  let lines = credits.get(fileset);
  if (lines === undefined) {
    const list = await get(key, `/bibles/${encodeURIComponent(bible)}/copyright`, "");
    const set = (Array.isArray(list) ? list : []).find((c: any) => c.id === fileset);
    const owners = (set?.copyright?.organizations || []).map((o: any) => o.translations?.[0]?.name || o.slug || "");
    lines = [set?.copyright?.copyright, ...owners].filter(Boolean).join(". ");
    credits.set(fileset, lines);
  }
  return `${lines ? `${lines}. ` : ""}From Bible Brain, Faith Comes By Hearing.`;
}

export const bibleBrain: Catalogue = {
  id: "bb",
  async recordings() {
    const key = await glossa.secret.get();
    if (!key) return [];
    const lang = await language();
    const out: Recording[] = [];
    for (let page = 1; page <= PAGES; page++) {
      const reply = await get(key, "/bibles", `&language_code=${lang}&media=audio&limit=50&page=${page}`);
      for (const bible of reply.data || []) {
        for (const list of Object.values(bible.filesets || {}) as any[]) {
          for (const f of list) if (playable(f)) out.push({ id: `${bible.abbr}/${f.id}`, name: label(bible, f) });
        }
      }
      if (page >= (reply.meta?.pagination?.total_pages || 1)) break;
    }
    return out;
  },
  async chapter(rest, book, n) {
    const [bible, fileset] = rest.split("/");
    if (!bible || !fileset) throw plain("That recording is not one of Bible Brain's.");
    const key = await savedKey();
    const reply = await get(key, `/bibles/filesets/${encodeURIComponent(fileset)}/${book}/${n}`, "");
    const url = reply.data?.[0]?.path;
    if (!url) throw plain("Bible Brain has no recording of this chapter in this set.", "not_found");
    return { url, attribution: await credit(key, bible, fileset) };
  },
};
