// The web version's background half: it holds the person's files and runs the Go core (cmd/glossa-web) as
// WebAssembly. The page sends it commands; it answers once what they changed has been saved.

import { loadCore } from "./core";
import { idbStore } from "./idb";
import { MemFS, normalize } from "./memfs";
import type { FromWorker, ToWorker } from "./protocol";

const DATA = "/glossa", TEMP = "/tmp";
// Saved: the library folder. Lock files are not, or one left by a closed tab would lock the library for good.
const kept = (path: string) => (path === DATA || path.startsWith(DATA + "/")) && !path.endsWith(".lock");
const SAVE_EVERY_MS = 1000; // for work that goes on after a command has answered, such as indexing

const scope = self as unknown as Record<string, any>;
const send = (m: FromWorker) => self.postMessage(m);
const queue: ToWorker[] = [];
let handle = (m: ToWorker) => void queue.push(m);
self.onmessage = (e: MessageEvent<ToWorker>) => handle(e.data);

async function start(): Promise<void> {
  const fs = new MemFS(await idbStore("glossa"), kept);
  await fs.load();
  fs.mkdirAll(DATA);
  fs.mkdirAll(TEMP);
  const save = () => fs.commit().catch((e) => send({ type: "save-failed", text: String(e) }));
  setInterval(save, SAVE_EVERY_MS);

  scope.fs = fs.api((line) => console.log(line));
  scope.path = { resolve: (...parts: string[]) => parts.reduce((at, p) => normalize(p, at), "/") };
  scope.process = {
    getuid: () => 0, getgid: () => 0, geteuid: () => 0, getegid: () => 0, getgroups: () => [], pid: 1, ppid: 0,
    umask: () => 0, cwd: () => "/", chdir: () => {},
  };
  const base = new URL(import.meta.env.BASE_URL, self.location.href);
  scope.glossaCore = await loadCore(fetch(new URL("../glossacore.wasm", base)), fs, (line) => console.log(line));
  await import(/* @vite-ignore */ new URL("../wasm_exec.js", base).href);
  const go = new scope.Go();
  go.env = { HOME: DATA, TMPDIR: TEMP };

  let wanted = "";
  scope.glossaConfig = { dataDir: DATA, tempDir: TEMP, timeZone: Intl.DateTimeFormat().resolvedOptions().timeZone };
  scope.glossaEmit = (name: string, data: string) => send({ type: "emit", name, data });
  scope.glossaDone = (n: number, ok: boolean, text: string) =>
    void save().then(() => {
      const bytes = wanted ? fs.readFile(wanted) : null;
      if (bytes) {
        send({ type: "file", path: wanted, bytes });
        wanted = "";
      }
      send({ type: "done", n, ok, text });
    });
  const started = new Promise<void>((resolve, reject) => {
    scope.glossaStarted = (error: string) => (error ? reject(new Error(error)) : resolve());
  });
  const wasm = await WebAssembly.instantiateStreaming(fetch(new URL("../glossa.wasm", base)), go.importObject);
  void go.run(wasm.instance).then(() => send({ type: "failed", text: "OpenGlossa stopped." }));
  await started;

  handle = (m) => {
    if (m.type === "call") scope.glossaRun(m.n, m.id, m.params);
    else if (m.type === "want") {
      wanted = m.path;
      fs.mkdirAll(normalize(m.path + "/.."));
    } else {
      const paths = m.files.map((f, i) => {
        const path = `${TEMP}/uploads/${Date.now()}-${m.n}-${i}/${f.name.replace(/[/\\]/g, "_")}`;
        fs.writeFile(path, f.bytes);
        return path;
      });
      send({ type: "done", n: m.n, ok: true, text: JSON.stringify(paths) });
    }
  };
  queue.splice(0).forEach(handle);
  send({ type: "ready" });
}

// One tab at a time: two would each hold the files in memory and save over one another.
void navigator.locks.request("glossa-library", { ifAvailable: true }, async (lock) => {
  if (!lock) return send({ type: "busy-elsewhere" });
  try {
    await start();
  } catch (e) {
    send({ type: "failed", text: String(e) });
  }
  await new Promise(() => {}); // hold the lock for as long as the page is open
});
