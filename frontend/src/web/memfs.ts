// The files of the web version of Glossa. A browser has no file system for the Go core, so this is one: files are held
// in memory, and commit writes what changed to the browser's database in one transaction, so what is saved is always
// the files as they stood at one moment. It offers the calls Go's WebAssembly runtime makes (those of Node's fs).

export const CHUNK = 64 * 1024;

export interface Meta { dir: boolean; mode: number; mtime: number; size: number }
export interface Change {
  removed: string[]; // paths to forget, with their contents
  meta: [string, Meta][];
  chunks: [string, number, Uint8Array][];
  truncated: [string, number][]; // drop the chunks of a path from this index on
}
export interface Store {
  load(): Promise<{ meta: [string, Meta][]; chunks: [string, number, Uint8Array][] }>;
  save(change: Change): Promise<void>;
}

interface Node { meta: Meta; data: Uint8Array }
interface Open { path: string; node: Node; flags: number; at: number }
type Callback = (err: Error | null, ...result: unknown[]) => void;

export const constants = { O_RDONLY: 0, O_WRONLY: 1, O_RDWR: 2, O_CREAT: 64, O_EXCL: 128, O_TRUNC: 512, O_APPEND: 1024, O_DIRECTORY: 65536 };

const S_IFDIR = 0o040000, S_IFREG = 0o100000;

function fail(code: string): never {
  const e = new Error(code) as Error & { code: string };
  e.code = code;
  throw e;
}

export function normalize(path: string, cwd = "/"): string {
  const parts: string[] = [];
  for (const p of (path.startsWith("/") ? path : cwd + "/" + path).split("/")) {
    if (p === "..") parts.pop();
    else if (p && p !== ".") parts.push(p);
  }
  return "/" + parts.join("/");
}

const parent = (path: string) => path.slice(0, path.lastIndexOf("/")) || "/";

export class MemFS {
  private nodes = new Map<string, Node>([["/", { meta: { dir: true, mode: 0o755, mtime: 0, size: 0 }, data: new Uint8Array() }]]);
  private open_ = new Map<number, Open>();
  private nextFd = 100;
  private dirtyMeta = new Set<string>();
  private dirtyChunks = new Map<string, Set<number>>();
  private removed = new Set<string>();
  private truncated = new Map<string, number>();
  private saving: Promise<void> = Promise.resolve();

  // kept says which paths are saved; the rest last only as long as the page.
  constructor(private store: Store, private kept: (path: string) => boolean) {}

  async load(): Promise<void> {
    const { meta, chunks } = await this.store.load();
    for (const [path, m] of meta) this.nodes.set(path, { meta: m, data: new Uint8Array(m.size) });
    for (const [path, i, bytes] of chunks) {
      const node = this.nodes.get(path);
      if (node && i * CHUNK < node.meta.size) node.data.set(bytes.subarray(0, node.meta.size - i * CHUNK), i * CHUNK);
    }
  }

  // commit saves everything changed since the last one. What is saved is taken now, and saves happen in order.
  commit(): Promise<void> {
    if (!this.dirtyMeta.size && !this.removed.size && !this.dirtyChunks.size && !this.truncated.size) return this.saving;
    const change: Change = { removed: [...this.removed], meta: [], chunks: [], truncated: [...this.truncated] };
    for (const path of this.dirtyMeta) {
      const node = this.nodes.get(path);
      if (node) change.meta.push([path, { ...node.meta }]);
    }
    for (const [path, set] of this.dirtyChunks) {
      const node = this.nodes.get(path);
      if (!node) continue;
      for (const i of set) if (i * CHUNK < node.meta.size) change.chunks.push([path, i, node.data.slice(i * CHUNK, Math.min(node.meta.size, (i + 1) * CHUNK))]);
    }
    this.clearDirty();
    const save = this.saving.catch(() => {}).then(() => this.store.save(change)).catch((e) => {
      // Not saved: mark it all again, so the next commit tries once more.
      for (const [path] of change.meta) this.touch(path, 0, this.nodes.get(path)?.meta.size ?? 0);
      for (const path of change.removed) if (!this.nodes.has(path)) this.removed.add(path);
      throw e;
    });
    this.saving = save;
    return save;
  }

  private clearDirty() {
    this.dirtyMeta.clear();
    this.dirtyChunks.clear();
    this.removed.clear();
    this.truncated.clear();
  }

  // touch marks a file's details, and the bytes from start to end, as changed.
  private touch(path: string, start = 0, end = 0) {
    if (!this.kept(path)) return;
    this.dirtyMeta.add(path);
    if (end <= start) return;
    let set = this.dirtyChunks.get(path);
    if (!set) this.dirtyChunks.set(path, (set = new Set()));
    for (let i = Math.floor(start / CHUNK); i * CHUNK < end; i++) set.add(i);
  }

  private forget(path: string) {
    this.nodes.delete(path);
    this.dirtyMeta.delete(path);
    this.dirtyChunks.delete(path);
    this.truncated.delete(path);
    if (this.kept(path)) this.removed.add(path);
  }

  private node(path: string): Node {
    return this.nodes.get(path) ?? fail("ENOENT");
  }

  private dirNode(path: string): Node {
    const n = this.node(path);
    return n.meta.dir ? n : fail("ENOTDIR");
  }

  private children(path: string): string[] {
    const prefix = path === "/" ? "/" : path + "/";
    return [...this.nodes.keys()].filter((p) => p !== "/" && p.startsWith(prefix) && !p.includes("/", prefix.length));
  }

  private create(path: string, dir: boolean, mode: number): Node {
    this.dirNode(parent(path));
    const node: Node = { meta: { dir, mode: mode & 0o777, mtime: Date.now(), size: 0 }, data: new Uint8Array() };
    this.nodes.set(path, node);
    this.touch(path);
    return node;
  }

  private resize(path: string, node: Node, size: number) {
    const old = node.meta.size;
    if (size > node.data.length) {
      const grown = new Uint8Array(Math.max(size, node.data.length * 2));
      grown.set(node.data.subarray(0, old));
      node.data = grown;
    } else if (size < old) {
      node.data.fill(0, size, old);
    }
    node.meta.size = size;
    node.meta.mtime = Date.now();
    if (size < old && this.kept(path)) {
      const from = Math.floor(size / CHUNK);
      this.truncated.set(path, Math.min(from, this.truncated.get(path) ?? from));
      this.touch(path, from * CHUNK, size);
    } else this.touch(path, old, size);
  }

  private stats(node: Node, path: string) {
    const { dir, mode, mtime, size } = node.meta;
    let ino = 0;
    for (let i = 0; i < path.length; i++) ino = (ino * 31 + path.charCodeAt(i)) >>> 0;
    return {
      dev: 1, ino, mode: (dir ? S_IFDIR : S_IFREG) | mode, nlink: 1, uid: 0, gid: 0, rdev: 0, size, blksize: 4096, blocks: Math.ceil(size / 512),
      atimeMs: mtime, mtimeMs: mtime, ctimeMs: mtime, isDirectory: () => dir,
    };
  }

  private fd(fd: number): Open {
    return this.open_.get(fd) ?? fail("EBADF");
  }

  // The calls, as plain functions that throw; api() gives them Node's callback form.
  openSync(path: string, flags: number, mode: number): number {
    path = normalize(path);
    let node = this.nodes.get(path);
    if (node && flags & constants.O_CREAT && flags & constants.O_EXCL) fail("EEXIST");
    if (!node) node = flags & constants.O_CREAT ? this.create(path, false, mode) : fail("ENOENT");
    else if (flags & constants.O_TRUNC && !node.meta.dir) this.resize(path, node, 0);
    this.open_.set(++this.nextFd, { path, node, flags, at: 0 });
    return this.nextFd;
  }

  readSync(fd: number, buf: Uint8Array, offset: number, length: number, position: number | null): number {
    const f = this.fd(fd);
    if (f.node.meta.dir) fail("EISDIR");
    const from = position ?? f.at;
    const n = Math.max(0, Math.min(length, f.node.meta.size - from));
    buf.set(f.node.data.subarray(from, from + n), offset);
    if (position === null) f.at = from + n;
    return n;
  }

  writeSync(fd: number, buf: Uint8Array, offset = 0, length = buf.length - offset, position: number | null = null): number {
    const f = this.fd(fd);
    const from = f.flags & constants.O_APPEND ? f.node.meta.size : position ?? f.at;
    if (from + length > f.node.meta.size) this.resize(f.path, f.node, from + length);
    f.node.data.set(buf.subarray(offset, offset + length), from);
    f.node.meta.mtime = Date.now();
    // A file removed or renamed while open is no longer at its path.
    if (this.nodes.get(f.path) === f.node) this.touch(f.path, from, from + length);
    if (position === null) f.at = from + length;
    return length;
  }

  closeSync(fd: number): void {
    if (!this.open_.delete(fd)) fail("EBADF");
  }

  fstatSync(fd: number) {
    const f = this.fd(fd);
    return this.stats(f.node, f.path);
  }

  ftruncateSync(fd: number, size: number): void {
    const f = this.fd(fd);
    this.resize(f.path, f.node, size);
  }

  utimesSync(path: string, mtimeMs: number): void {
    path = normalize(path);
    this.node(path).meta.mtime = mtimeMs;
    this.touch(path);
  }

  mkdirSync(path: string, mode: number): void {
    path = normalize(path);
    if (this.nodes.has(path)) fail("EEXIST");
    this.create(path, true, mode);
  }

  readdirSync(path: string): string[] {
    path = normalize(path);
    this.dirNode(path);
    return this.children(path).map((p) => p.slice(p.lastIndexOf("/") + 1));
  }

  statSync(path: string) {
    path = normalize(path);
    return this.stats(this.node(path), path);
  }

  unlinkSync(path: string): void {
    path = normalize(path);
    if (this.node(path).meta.dir) fail("EISDIR");
    this.forget(path);
  }

  rmdirSync(path: string): void {
    path = normalize(path);
    this.dirNode(path);
    if (this.children(path).length) fail("ENOTEMPTY");
    this.forget(path);
  }

  renameSync(from: string, to: string): void {
    from = normalize(from);
    to = normalize(to);
    const node = this.node(from);
    this.dirNode(parent(to));
    if (from === to) return;
    if (to.startsWith(from + "/")) fail("EINVAL");
    const there = this.nodes.get(to);
    if (there) {
      if (there.meta.dir !== node.meta.dir) fail(there.meta.dir ? "EISDIR" : "ENOTDIR");
      if (there.meta.dir && this.children(to).length) fail("ENOTEMPTY");
      this.forget(to);
    }
    const moving = [...this.nodes.keys()].filter((p) => p === from || p.startsWith(from + "/"));
    for (const p of moving) {
      const n = this.nodes.get(p)!;
      const dest = to + p.slice(from.length);
      this.forget(p);
      this.nodes.set(dest, n);
      this.touch(dest, 0, n.meta.size);
      for (const f of this.open_.values()) if (f.node === n) f.path = dest;
    }
  }

  truncateSync(path: string, size: number): void {
    path = normalize(path);
    this.resize(path, this.node(path), size);
  }

  // readFile and writeFile are for the worker's own use: files picked in, and saved out.
  readFile(path: string): Uint8Array | null {
    const node = this.nodes.get(normalize(path));
    return node && !node.meta.dir ? node.data.slice(0, node.meta.size) : null;
  }

  writeFile(path: string, bytes: Uint8Array): void {
    this.mkdirAll(parent(normalize(path)));
    const fd = this.openSync(path, constants.O_WRONLY | constants.O_CREAT | constants.O_TRUNC, 0o600);
    this.writeSync(fd, bytes, 0, bytes.length, 0);
    this.open_.delete(fd);
  }

  mkdirAll(path: string): void {
    path = normalize(path);
    if (this.nodes.has(path)) return;
    this.mkdirAll(parent(path));
    this.create(path, true, 0o700);
  }

  // api is the object Go's runtime calls as globalThis.fs.
  api(log: (line: string) => void) {
    // The answer goes back in a later microtask, as a real file system's would.
    const call = (cb: Callback, run: () => unknown) => {
      let result: unknown;
      try {
        result = run();
      } catch (e) {
        queueMicrotask(() => cb(e as Error));
        return;
      }
      queueMicrotask(() => cb(null, result));
    };
    const nothing = (cb: Callback) => call(cb, () => undefined);
    const decoder = new TextDecoder();
    return {
      constants,
      // Standard output and errors: the Go runtime writes its log here.
      writeSync: (fd: number, buf: Uint8Array) => {
        if (fd > 2) return this.writeSync(fd, buf);
        log(decoder.decode(buf));
        return buf.length;
      },
      open: (path: string, flags: number, mode: number, cb: Callback) => call(cb, () => this.openSync(path, flags, mode)),
      close: (fd: number, cb: Callback) => call(cb, () => void this.open_.delete(fd)),
      read: (fd: number, buf: Uint8Array, offset: number, length: number, position: number | null, cb: Callback) =>
        call(cb, () => this.readSync(fd, buf, offset, length, position)),
      write: (fd: number, buf: Uint8Array, offset: number, length: number, position: number | null, cb: Callback) =>
        call(cb, () => {
          if (fd > 2) return this.writeSync(fd, buf, offset, length, position);
          log(decoder.decode(buf.subarray(offset, offset + length)));
          return length;
        }),
      stat: (path: string, cb: Callback) => call(cb, () => this.statSync(path)),
      lstat: (path: string, cb: Callback) => call(cb, () => this.statSync(path)),
      fstat: (fd: number, cb: Callback) => call(cb, () => this.stats(this.fd(fd).node, this.fd(fd).path)),
      mkdir: (path: string, mode: number, cb: Callback) => call(cb, () => this.mkdirSync(path, mode)),
      readdir: (path: string, cb: Callback) => call(cb, () => this.readdirSync(path)),
      unlink: (path: string, cb: Callback) => call(cb, () => this.unlinkSync(path)),
      rmdir: (path: string, cb: Callback) => call(cb, () => this.rmdirSync(path)),
      rename: (from: string, to: string, cb: Callback) => call(cb, () => this.renameSync(from, to)),
      truncate: (path: string, size: number, cb: Callback) => call(cb, () => this.truncateSync(path, size)),
      ftruncate: (fd: number, size: number, cb: Callback) => call(cb, () => this.resize(this.fd(fd).path, this.fd(fd).node, size)),
      fsync: (_fd: number, cb: Callback) => nothing(cb),
      utimes: (path: string, _atime: number, mtime: number, cb: Callback) => call(cb, () => this.utimesSync(path, mtime * 1000)),
      chmod: (_path: string, _mode: number, cb: Callback) => nothing(cb),
      fchmod: (_fd: number, _mode: number, cb: Callback) => nothing(cb),
      chown: (_path: string, _uid: number, _gid: number, cb: Callback) => nothing(cb),
      fchown: (_fd: number, _uid: number, _gid: number, cb: Callback) => nothing(cb),
      lchown: (_path: string, _uid: number, _gid: number, cb: Callback) => nothing(cb),
      link: (_from: string, _to: string, cb: Callback) => call(cb, () => fail("ENOSYS")),
      symlink: (_from: string, _to: string, cb: Callback) => call(cb, () => fail("ENOSYS")),
      readlink: (_path: string, cb: Callback) => call(cb, () => fail("EINVAL")),
    };
  }
}
