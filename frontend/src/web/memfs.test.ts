import { describe, expect, it } from "vitest";
import { CHUNK, type Change, MemFS, type Store, constants } from "./memfs";

// A store that keeps what the database would.
function fakeStore() {
  const meta = new Map<string, Change["meta"][number][1]>();
  const chunks = new Map<string, Map<number, Uint8Array>>();
  let fail = false;
  const store: Store = {
    load: async () => ({
      meta: [...meta],
      chunks: [...chunks].flatMap(([p, m]) => [...m].map(([i, b]) => [p, i, b] as [string, number, Uint8Array])),
    }),
    save: async (c) => {
      if (fail) throw new Error("full");
      for (const p of c.removed) { meta.delete(p); chunks.delete(p); }
      for (const [p, from] of c.truncated) for (const i of chunks.get(p)?.keys() ?? []) if (i >= from) chunks.get(p)!.delete(i);
      for (const [p, m] of c.meta) meta.set(p, m);
      for (const [p, i, b] of c.chunks) (chunks.get(p) ?? chunks.set(p, new Map()).get(p)!).set(i, b);
    },
  };
  return { store, full: (v: boolean) => (fail = v) };
}

const keep = (p: string) => p.startsWith("/glossa");
const bytes = (n: number, v: number) => new Uint8Array(n).fill(v);
async function reopen(store: Store) {
  const fs = new MemFS(store, keep);
  await fs.load();
  return fs;
}

describe("the web version's files", () => {
  it("come back as they were after writes, renames, shortening and removal", async () => {
    const { store } = fakeStore();
    const fs = await reopen(store);
    fs.writeFile("/glossa/a.db", bytes(CHUNK * 3, 1));
    fs.writeFile("/glossa/tmp", bytes(10, 2));
    fs.writeFile("/glossa/gone", bytes(10, 3));
    fs.writeFile("/tmp/scratch", bytes(10, 4));
    await fs.commit();
    fs.truncateSync("/glossa/a.db", 5);
    fs.truncateSync("/glossa/a.db", CHUNK * 2); // grows again, with zeros
    fs.renameSync("/glossa/tmp", "/glossa/module.db");
    fs.unlinkSync("/glossa/gone");
    await fs.commit();

    const next = await reopen(store);
    const a = next.readFile("/glossa/a.db")!;
    expect([a.length, a[4], a[5], a[CHUNK * 2 - 1]]).toEqual([CHUNK * 2, 1, 0, 0]);
    expect(next.readFile("/glossa/module.db")).toEqual(bytes(10, 2));
    expect(next.readdirSync("/glossa").sort()).toEqual(["a.db", "module.db"]);
    expect(next.readFile("/tmp/scratch")).toBeNull();
  });

  it("are saved by the next commit when one fails", async () => {
    const { store, full } = fakeStore();
    const fs = await reopen(store);
    fs.writeFile("/glossa/note", bytes(3, 7));
    full(true);
    await expect(fs.commit()).rejects.toThrow("full");
    full(false);
    await fs.commit();
    expect((await reopen(store)).readFile("/glossa/note")).toEqual(bytes(3, 7));
  });

  it("refuses to create over a file that must be new", async () => {
    const fs = await reopen(fakeStore().store);
    fs.writeFile("/glossa/a", bytes(1, 1));
    expect(() => fs.openSync("/glossa/a", constants.O_CREAT | constants.O_EXCL, 0o600)).toThrow("EEXIST");
  });
});
