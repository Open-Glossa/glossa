// Where the web version's files are kept: the browser's own database (IndexedDB), on this device only.

import type { Change, Meta, Store } from "./memfs";

const done = <T>(r: IDBRequest<T>) =>
  new Promise<T>((resolve, reject) => {
    r.onsuccess = () => resolve(r.result);
    r.onerror = () => reject(r.error);
  });

export async function idbStore(name: string): Promise<Store> {
  const opening = indexedDB.open(name, 1);
  opening.onupgradeneeded = () => {
    opening.result.createObjectStore("meta");
    opening.result.createObjectStore("chunks");
  };
  const db = await done(opening);
  return {
    async load() {
      const t = db.transaction(["meta", "chunks"]);
      const meta = t.objectStore("meta"), chunks = t.objectStore("chunks");
      const [paths, metas, keys, data] = await Promise.all([done(meta.getAllKeys()), done(meta.getAll()), done(chunks.getAllKeys()), done(chunks.getAll())]);
      return {
        meta: paths.map((p, i) => [p as string, metas[i] as Meta]),
        chunks: (keys as [string, number][]).map(([p, n], i) => [p, n, data[i] as Uint8Array]),
      };
    },
    save(change: Change) {
      return new Promise<void>((resolve, reject) => {
        const t = db.transaction(["meta", "chunks"], "readwrite", { durability: "strict" });
        t.oncomplete = () => resolve();
        t.onabort = () => reject(t.error);
        const meta = t.objectStore("meta"), chunks = t.objectStore("chunks");
        // [path] sorts before every [path, n], and [path, []] after them.
        for (const path of change.removed) {
          meta.delete(path);
          chunks.delete(IDBKeyRange.bound([path], [path, []]));
        }
        for (const [path, from] of change.truncated) chunks.delete(IDBKeyRange.bound([path, from], [path, []]));
        for (const [path, m] of change.meta) meta.put(m, path);
        for (const [path, i, bytes] of change.chunks) chunks.put(bytes, [path, i]);
      });
    },
  };
}
