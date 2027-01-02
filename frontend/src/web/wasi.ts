// The system calls the Rust core's WebAssembly module makes (WASI preview 1), answered from the web version's files
// (memfs.ts), so that the core and the Go program see the same ones.

import { constants, MemFS, normalize } from "./memfs";

const ERRNO: Record<string, number> = { EBADF: 8, EEXIST: 20, EINVAL: 28, EISDIR: 31, ENOENT: 44, ENOSYS: 52, ENOTDIR: 54, ENOTEMPTY: 55 };
const EIO = 29;
const DIR = 3, FILE = 4, CHARACTER = 2;
const O_CREAT = 1, O_DIRECTORY = 2, O_EXCL = 4, O_TRUNC = 8, APPEND = 1;
const WRITE_RIGHT = 1n << 6n;
const ROOT = 3; // the one folder the module starts with: "/"

interface Open { path: string; fd?: number; at: number; append: boolean }

class Errno {
  constructor(readonly n: number) {}
}

export function wasi(fs: MemFS, memory: () => WebAssembly.Memory, log: (line: string) => void) {
  const open = new Map<number, Open>([[ROOT, { path: "/", at: 0, append: false }]]);
  let next = ROOT + 1;
  const view = () => new DataView(memory().buffer);
  const bytes = (p: number, n: number) => new Uint8Array(memory().buffer, p, n);
  const decoder = new TextDecoder(), encoder = new TextEncoder();
  const file = (fd: number) => {
    const f = open.get(fd);
    if (!f) throw new Errno(ERRNO.EBADF);
    return f;
  };
  const handle = (fd: number) => file(fd).fd ?? fail(ERRNO.EISDIR);
  const fail = (n: number): never => {
    throw new Errno(n);
  };
  const pathAt = (fd: number, p: number, n: number) => normalize(decoder.decode(bytes(p, n).slice()), file(fd).path);

  const filestat = (out: number, s: { ino: number; size: number; mtimeMs: number; isDirectory(): boolean }) => {
    const v = view();
    bytes(out, 64).fill(0);
    v.setBigUint64(out, 1n, true);
    v.setBigUint64(out + 8, BigInt(s.ino), true);
    v.setUint8(out + 16, s.isDirectory() ? DIR : FILE);
    v.setBigUint64(out + 24, 1n, true);
    v.setBigUint64(out + 32, BigInt(s.size), true);
    const time = BigInt(Math.floor(s.mtimeMs)) * 1_000_000n;
    for (const at of [40, 48, 56]) v.setBigUint64(out + at, time, true);
  };

  // Each of the buffers a read or write names: (pointer, length) pairs.
  const each = (iovs: number, count: number, f: (b: Uint8Array) => number) => {
    let total = 0;
    for (let i = 0; i < count; i++) {
      const p = view().getUint32(iovs + 8 * i, true), n = view().getUint32(iovs + 8 * i + 4, true);
      const done = f(bytes(p, n));
      total += done;
      if (done < n) break;
    }
    return total;
  };

  const calls: Record<string, (...a: any[]) => void> = {
    random_get: (p: number, n: number) => {
      for (let i = 0; i < n; i += 65536) crypto.getRandomValues(bytes(p + i, Math.min(65536, n - i)));
    },
    environ_get: () => {},
    environ_sizes_get: (count: number, size: number) => {
      view().setUint32(count, 0, true);
      view().setUint32(size, 0, true);
    },
    clock_time_get: (id: number, _precision: bigint, out: number) => {
      const ms = id === 0 ? Date.now() : performance.now();
      view().setBigUint64(out, BigInt(Math.round(ms * 1000)) * 1000n, true);
    },
    fd_prestat_get: (fd: number, out: number) => {
      if (fd !== ROOT) fail(ERRNO.EBADF);
      view().setUint32(out, 0, true);
      view().setUint32(out + 4, 1, true);
    },
    fd_prestat_dir_name: (fd: number, p: number, n: number) => {
      if (fd !== ROOT) fail(ERRNO.EBADF);
      bytes(p, n).set(encoder.encode("/").subarray(0, n));
    },
    fd_fdstat_get: (fd: number, out: number) => {
      const type = fd < ROOT ? CHARACTER : file(fd).fd === undefined ? DIR : FILE;
      bytes(out, 24).fill(0);
      view().setUint8(out, type);
      view().setUint16(out + 2, file_flags(fd), true);
      view().setBigUint64(out + 8, 0xffffffffn, true);
      view().setBigUint64(out + 16, 0xffffffffn, true);
    },
    fd_fdstat_set_flags: (fd: number, flags: number) => {
      file(fd).append = (flags & APPEND) !== 0;
    },
    fd_filestat_get: (fd: number, out: number) => {
      const f = file(fd);
      filestat(out, f.fd === undefined ? fs.statSync(f.path) : fs.fstatSync(f.fd));
    },
    fd_filestat_set_size: (fd: number, size: bigint) => fs.ftruncateSync(handle(fd), Number(size)),
    // A move of the library keeps each file's time.
    fd_filestat_set_times: (fd: number, _atime: bigint, mtime: bigint, flags: number) => {
      fs.utimesSync(file(fd).path, flags & 8 ? Date.now() : Number(mtime / 1_000_000n));
    },
    fd_read: (fd: number, iovs: number, count: number, out: number) => {
      const f = file(fd), h = handle(fd);
      const n = each(iovs, count, (b) => {
        const got = fs.readSync(h, b, 0, b.length, f.at);
        f.at += got;
        return got;
      });
      view().setUint32(out, n, true);
    },
    fd_write: (fd: number, iovs: number, count: number, out: number) => {
      let n: number;
      if (fd === 1 || fd === 2) {
        n = each(iovs, count, (b) => (log(decoder.decode(b.slice())), b.length));
      } else {
        const f = file(fd), h = handle(fd);
        n = each(iovs, count, (b) => {
          if (f.append) f.at = fs.fstatSync(h).size;
          const done = fs.writeSync(h, b, 0, b.length, f.at);
          f.at += done;
          return done;
        });
      }
      view().setUint32(out, n, true);
    },
    fd_seek: (fd: number, offset: bigint, whence: number, out: number) => {
      const f = file(fd), h = handle(fd);
      const from = whence === 0 ? 0 : whence === 1 ? f.at : fs.fstatSync(h).size;
      const at = from + Number(offset);
      if (at < 0) fail(ERRNO.EINVAL);
      f.at = at;
      view().setBigUint64(out, BigInt(at), true);
    },
    fd_sync: (fd: number) => void file(fd), // what is written is saved after each command
    fd_close: (fd: number) => {
      const f = file(fd);
      if (f.fd !== undefined) fs.closeSync(f.fd);
      open.delete(fd);
    },
    // The entries of a folder from the one numbered cookie on, each a 24-byte header and a name. The last is cut
    // short where the buffer ends, and a buffer that is not filled says there are no more.
    fd_readdir: (fd: number, p: number, n: number, cookie: bigint, out: number) => {
      const { path } = file(fd);
      const names = fs.readdirSync(path);
      let used = 0;
      for (let i = Number(cookie); i < names.length && used < n; i++) {
        const name = encoder.encode(names[i]);
        const s = fs.statSync(normalize(names[i], path));
        const entry = new Uint8Array(24 + name.length);
        const v = new DataView(entry.buffer);
        v.setBigUint64(0, BigInt(i + 1), true);
        v.setBigUint64(8, BigInt(s.ino), true);
        v.setUint32(16, name.length, true);
        v.setUint8(20, s.isDirectory() ? DIR : FILE);
        entry.set(name, 24);
        const fits = Math.min(entry.length, n - used);
        bytes(p + used, fits).set(entry.subarray(0, fits));
        used += fits;
      }
      view().setUint32(out, used, true);
    },
    path_open: (dir: number, _lookup: number, p: number, n: number, flags: number, rights: bigint, _inherit: bigint, fdflags: number, out: number) => {
      const path = pathAt(dir, p, n);
      let isDir = false;
      try {
        isDir = fs.statSync(path).isDirectory();
      } catch (e) {
        if ((e as { code?: string }).code !== "ENOENT") throw e;
      }
      const f: Open = { path, at: 0, append: (fdflags & APPEND) !== 0 };
      if (!isDir) {
        if (flags & O_DIRECTORY) {
          fs.statSync(path); // ENOENT if it is not there
          fail(ERRNO.ENOTDIR);
        }
        let mode = rights & WRITE_RIGHT ? constants.O_RDWR : constants.O_RDONLY;
        if (flags & O_CREAT) mode |= constants.O_CREAT;
        if (flags & O_EXCL) mode |= constants.O_EXCL;
        if (flags & O_TRUNC) mode |= constants.O_TRUNC;
        f.fd = fs.openSync(path, mode, 0o600);
      } else if (flags & O_EXCL) fail(ERRNO.EEXIST);
      open.set(next, f);
      view().setUint32(out, next++, true);
    },
    path_filestat_get: (dir: number, _lookup: number, p: number, n: number, out: number) => filestat(out, fs.statSync(pathAt(dir, p, n))),
    path_filestat_set_times: (dir: number, _lookup: number, p: number, n: number, _atime: bigint, mtime: bigint, flags: number) => {
      fs.utimesSync(pathAt(dir, p, n), flags & 8 ? Date.now() : Number(mtime / 1_000_000n));
    },
    path_create_directory: (dir: number, p: number, n: number) => fs.mkdirSync(pathAt(dir, p, n), 0o700),
    path_remove_directory: (dir: number, p: number, n: number) => fs.rmdirSync(pathAt(dir, p, n)),
    path_unlink_file: (dir: number, p: number, n: number) => fs.unlinkSync(pathAt(dir, p, n)),
    path_rename: (from: number, p: number, n: number, to: number, q: number, m: number) => fs.renameSync(pathAt(from, p, n), pathAt(to, q, m)),
    path_readlink: () => fail(ERRNO.EINVAL), // there are no links
    // A sleep returns at once: there is one thread, so nothing could change while it slept.
    poll_oneoff: (subscriptions: number, events: number, count: number, out: number) => {
      for (let i = 0; i < count; i++) {
        bytes(events + 32 * i, 32).fill(0);
        view().setBigUint64(events + 32 * i, view().getBigUint64(subscriptions + 48 * i, true), true);
      }
      view().setUint32(out, count, true);
    },
  };
  const file_flags = (fd: number) => (fd >= ROOT && file(fd).append ? APPEND : 0);

  // Each call returns an error number: 0 for none.
  const imports: WebAssembly.ModuleImports = {
    proc_exit: (code: number) => {
      throw new Error(`the core stopped (${code})`);
    },
  };
  for (const [name, call] of Object.entries(calls)) {
    imports[name] = (...args: unknown[]) => {
      try {
        call(...args);
        return 0;
      } catch (e) {
        if (e instanceof Errno) return e.n;
        const code = (e as { code?: string }).code;
        if (code) return ERRNO[code] ?? EIO;
        log(String(e));
        return EIO;
      }
    };
  }
  return { wasi_snapshot_preview1: imports };
}
