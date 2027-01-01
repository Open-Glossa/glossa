// The Rust core of the web version: a WebAssembly module beside the Go one, which calls it through
// globalThis.glossaCore (internal/webcore).

import type { MemFS } from "./memfs";
import { wasi } from "./wasi";

export async function loadCore(source: Response | Promise<Response> | BufferSource, fs: MemFS, log: (line: string) => void) {
  const module =
    source instanceof ArrayBuffer || ArrayBuffer.isView(source)
      ? await WebAssembly.compile(source)
      : await WebAssembly.compileStreaming(source);
  // Each call gives a separate instance, with its own memory. Synchronous, which a worker allows at any size.
  const start = () => {
    let memory: WebAssembly.Memory;
    // The plugin engine calls the Go program back for all that a plugin can do (internal/plugin/engine_web.go).
    const glossa = { js_host: (data: number, fn: number, call: number) => (globalThis as any).glossaJSHost(data, fn, call) };
    const instance = new WebAssembly.Instance(module, { ...wasi(fs, () => memory, log), glossa });
    const exports = instance.exports as Record<string, any>;
    memory = exports.memory;
    exports._initialize?.();
    const decoder = new TextDecoder();
    return {
      exports,
      // n bytes of the module's memory. A later call may grow it, which leaves this view empty.
      bytes: (p: number, n: number) => new Uint8Array(memory.buffer, p, n),
      string: (p: number) => {
        const all = new Uint8Array(memory.buffer);
        return decoder.decode(all.slice(p, all.indexOf(0, p)));
      },
    };
  };
  // Every plugin runs in an instance of its own: one that fails badly there cannot touch the databases.
  return { ...start(), engine: start };
}
