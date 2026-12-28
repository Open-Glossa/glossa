// A catalogue is one place recordings come from. To add another, write one like bsb.ts, add it to the list in
// main.ts, and add the hosts it needs to plugin.json's permissions.

export interface Recording {
  id: string;
  name: string;
}

export interface Track {
  url: string;
  attribution: string;
}

export interface Catalogue {
  // The start of its recordings' ids, before the slash.
  id: string;
  // What it has now. One that is not set up (no key, say) has nothing.
  recordings(): Promise<Recording[]>;
  // One chapter. rest is the recording's id after the slash; book is a USFM code such as "JHN".
  chapter(rest: string, book: string, chapter: number): Promise<Track>;
}

export const plain = (message: string, code?: string): Error => Object.assign(new Error(message), { plain: true, code });
