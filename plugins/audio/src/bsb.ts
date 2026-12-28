// The Berean Standard Bible's narrations, which Berean dedicates to the public domain, from the Free Use Bible API.

import { Catalogue, plain } from "./catalogue";

const READERS: Record<string, string> = { souer: "Souer", hays: "Hays", david: "David" };

export const bsb: Catalogue = {
  id: "bsb",
  async recordings() {
    return Object.entries(READERS).map(([id, name]) => ({ id, name: `Berean Standard Bible, read by ${name}` }));
  },
  async chapter(reader, book, n) {
    if (!READERS[reader]) throw plain("There is no such reader.");
    return {
      url: `https://audio.bible.helloao.org/api/BSB/${book}/${n}/audio/${reader}.mp3`,
      attribution: "Berean Standard Bible audio, dedicated to the public domain (berean.bible/terms.htm), from the Free Use Bible API.",
    };
  },
};
