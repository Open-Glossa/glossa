// The Rust core of the web version: a WebAssembly module beside the Go one, which calls it through
// globalThis.glossaCore (internal/webcore).

import type { MemFS } from "./memfs";
import { wasi } from "./wasi";

export async function loadCore(source: Response | Promise<Response> | BufferSource, fs: MemFS, log: (line: string) => void) {
  let memory: WebAssembly.Memory;
  const imports = wasi(fs, () => memory, log);
  const { instance } =
    source instanceof ArrayBuffer || ArrayBuffer.isView(source)
      ? await WebAssembly.instantiate(source, imports)
      : await WebAssembly.instantiateStreaming(source, imports);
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
}
