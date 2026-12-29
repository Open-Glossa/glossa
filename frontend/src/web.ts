// The web version's side of api.ts, like mobile.ts for the phone app: it gives the page the same window.go.main.App
// and window.runtime the desktop app provides, answered by the Go core in a worker (web/worker.ts). It does nothing
// in the desktop and phone builds.

import { mobileBridge, type Native } from "./mobile";
import type { FromWorker, ToWorker } from "./web/protocol";

function download(name: string, bytes: Uint8Array): void {
  const a = document.createElement("a");
  a.href = URL.createObjectURL(new Blob([bytes as BlobPart]));
  a.download = name;
  a.click();
  setTimeout(() => URL.revokeObjectURL(a.href), 60_000);
}

// notice covers the page with a few words while it cannot be used.
function notice(text: string): HTMLElement {
  let el = document.getElementById("web-notice");
  if (!el) {
    el = document.createElement("div");
    el.id = "web-notice";
    el.setAttribute("role", "status");
    el.style.cssText = "position:fixed;inset:0;z-index:1000;display:grid;place-content:center;padding:2rem;text-align:center;background:var(--bg,Canvas);color:var(--text,CanvasText)";
    document.body.append(el);
  }
  el.textContent = text;
  return el;
}

// warn shows one line at the top of the page that stays until it is tapped.
function warn(text: string): void {
  if (document.getElementById("web-warning")) return;
  const el = document.createElement("button");
  el.id = "web-warning";
  el.type = "button";
  el.textContent = text;
  el.style.cssText = "position:fixed;inset:0.5rem 0.5rem auto;z-index:1000;padding:0.75rem 1rem;border:0;border-radius:0.75rem;background:#8a1f11;color:#fff;font:inherit";
  el.onclick = () => el.remove();
  document.body.append(el);
}

export function startWeb(): void {
  const worker = new Worker(new URL("./web/worker.ts", import.meta.url), { type: "module" });
  const post = (m: ToWorker, transfer: Transferable[] = []) => worker.postMessage(m, transfer);
  const saved = new Set<string>(); // files the worker has sent back
  const native: Native = {
    call: (n, id, params) => post({ type: "call", n, id, params }),
    openURL: (url) => void window.open(url, "_blank", "noopener"),
    pick(n, many) {
      const input = document.createElement("input");
      input.type = "file";
      input.multiple = many;
      input.addEventListener("cancel", () => bridge.done(n, true, "[]"));
      input.addEventListener("change", async () => {
        const files = await Promise.all([...(input.files ?? [])].map(async (f) => ({ name: f.name, bytes: new Uint8Array(await f.arrayBuffer()) })));
        post({ type: "upload", n, files }, files.map((f) => f.bytes.buffer));
      });
      input.click();
    },
    savePath(name) {
      const path = `/tmp/save/${name.replace(/[/\\]/g, "_")}`;
      saved.delete(path);
      post({ type: "want", path });
      return path;
    },
    saveOut: (path) => saved.delete(path),
  };
  const bridge = mobileBridge(native);
  const w = window as unknown as Record<string, unknown>;
  w.go = { main: { App: bridge.App } };
  w.runtime = bridge.runtime;
  // The limits are the phone app's (no folders, no other programs beside it), so the views treat it the same way.
  document.documentElement.dataset.web = "true";

  const loading = notice("Loading OpenGlossa…");
  worker.onmessage = (e: MessageEvent<FromWorker>) => {
    const m = e.data;
    if (m.type === "done") bridge.done(m.n, m.ok, m.text);
    else if (m.type === "emit") bridge.emit(m.name, m.data);
    else if (m.type === "file") {
      saved.add(m.path);
      download(m.path.slice(m.path.lastIndexOf("/") + 1), m.bytes);
    } else if (m.type === "ready") {
      loading.remove();
      void navigator.storage?.persist?.(); // ask the browser not to clear the library when space runs short
    } else if (m.type === "busy-elsewhere") notice("OpenGlossa is open in another tab. Close that tab, then reload this one.");
    else if (m.type === "save-failed") warn("OpenGlossa could not save your last change. Your browser may be out of space.");
    else notice(`OpenGlossa could not start. ${m.text}`);
  };
  worker.onerror = (e) => notice(`OpenGlossa could not start. ${e.message}`);
}
