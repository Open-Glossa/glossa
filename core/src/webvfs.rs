//! The SQLite file system of the web build: the "unix-none" one, with locks and WAL shared memory
//! kept in this module. A browser tab is one thread and one process, and only one tab may have the
//! library open, so that is all the locking there can be.

use rusqlite::ffi::*;
use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::{CStr, c_char, c_int, c_void};
use std::ptr;

pub const NAME: &CStr = c"glossa-web";

#[derive(Default)]
struct File {
    open: u32,
    shared: u32,
    /// The handle holding RESERVED or above, and its level.
    writer: Option<(usize, c_int)>,
    /// WAL index pages and the slots held: readers, or -1 for a writer.
    shm: Vec<Box<[u64]>>,
    slots: [i32; SQLITE_SHM_NLOCK as usize],
    shm_open: u32,
}

thread_local! {
    static FILES: RefCell<HashMap<Vec<u8>, File>> = RefCell::new(HashMap::new());
}

/// An open file: SQLite's handle first, then the wrapped one.
#[repr(C)]
struct Handle {
    base: sqlite3_file,
    inner: *mut sqlite3_file,
    name: *mut Vec<u8>,
    level: c_int,
    shm: bool,
    shared_slots: u32,
    exclusive_slots: u32,
}

unsafe fn handle<'a>(f: *mut sqlite3_file) -> &'a mut Handle {
    unsafe { &mut *(f as *mut Handle) }
}

fn with<R>(h: &Handle, f: impl FnOnce(&mut File) -> R) -> R {
    // SAFETY: name lives from xOpen to xClose.
    let name = unsafe { &*h.name };
    FILES.with(|files| f(files.borrow_mut().entry(name.clone()).or_default()))
}

macro_rules! forward {
    ($name:ident($($arg:ident: $ty:ty),*) -> $ret:ty, $method:ident) => {
        unsafe extern "C" fn $name(f: *mut sqlite3_file, $($arg: $ty),*) -> $ret {
            unsafe {
                let inner = handle(f).inner;
                (*(*inner).pMethods).$method.unwrap()(inner, $($arg),*)
            }
        }
    };
}
forward!(read(buf: *mut c_void, n: c_int, at: i64) -> c_int, xRead);
forward!(
    write(buf: *const c_void, n: c_int, at: i64) -> c_int,
    xWrite
);
forward!(truncate(size: i64) -> c_int, xTruncate);
forward!(sync(flags: c_int) -> c_int, xSync);
forward!(file_size(size: *mut i64) -> c_int, xFileSize);
forward!(
    file_control(op: c_int, arg: *mut c_void) -> c_int,
    xFileControl
);
forward!(sector_size() -> c_int, xSectorSize);
forward!(characteristics() -> c_int, xDeviceCharacteristics);

unsafe extern "C" fn lock(f: *mut sqlite3_file, level: c_int) -> c_int {
    let h = unsafe { handle(f) };
    let (me, mine) = (f as usize, h.level);
    if mine >= level {
        return SQLITE_OK;
    }
    let (rc, got) = with(h, |file| {
        let other = file.writer.filter(|w| w.0 != me);
        if level == SQLITE_LOCK_SHARED {
            if other.is_some_and(|w| w.1 >= SQLITE_LOCK_PENDING) {
                return (SQLITE_BUSY, mine);
            }
            file.shared += 1;
            return (SQLITE_OK, level);
        }
        if other.is_some() {
            return (SQLITE_BUSY, mine);
        }
        if level == SQLITE_LOCK_EXCLUSIVE && file.shared > 1 {
            // Keep new readers out until the others leave.
            file.writer = Some((me, SQLITE_LOCK_PENDING));
            return (SQLITE_BUSY, SQLITE_LOCK_PENDING);
        }
        file.writer = Some((me, level));
        (SQLITE_OK, level)
    });
    h.level = got;
    rc
}

unsafe extern "C" fn unlock(f: *mut sqlite3_file, level: c_int) -> c_int {
    let h = unsafe { handle(f) };
    let (me, mine) = (f as usize, h.level);
    if mine <= level {
        return SQLITE_OK;
    }
    with(h, |file| {
        if file.writer.is_some_and(|w| w.0 == me) {
            file.writer = None;
        }
        if level == SQLITE_LOCK_NONE && mine >= SQLITE_LOCK_SHARED {
            file.shared -= 1;
        }
    });
    h.level = level;
    SQLITE_OK
}

unsafe extern "C" fn check_reserved(f: *mut sqlite3_file, out: *mut c_int) -> c_int {
    let h = unsafe { handle(f) };
    let held = with(h, |file| file.writer.is_some());
    unsafe { *out = held as c_int };
    SQLITE_OK
}

unsafe extern "C" fn shm_map(
    f: *mut sqlite3_file,
    page: c_int,
    size: c_int,
    extend: c_int,
    out: *mut *mut c_void,
) -> c_int {
    let h = unsafe { handle(f) };
    let first = !h.shm;
    h.shm = true;
    let p = with(h, |file| {
        file.shm_open += first as u32;
        while extend != 0 && file.shm.len() <= page as usize {
            file.shm
                .push(vec![0u64; size as usize / 8].into_boxed_slice());
        }
        file.shm
            .get_mut(page as usize)
            .map_or(ptr::null_mut(), |p| p.as_mut_ptr() as *mut c_void)
    });
    unsafe { *out = p };
    SQLITE_OK
}

/// Gives back the slots in mask that h holds.
fn release(h: &mut Handle, mask: u32) {
    let (shared, exclusive) = (h.shared_slots & mask, h.exclusive_slots & mask);
    with(h, |file| {
        for (i, slot) in file.slots.iter_mut().enumerate() {
            if shared & (1 << i) != 0 {
                *slot -= 1;
            }
            if exclusive & (1 << i) != 0 {
                *slot = 0;
            }
        }
    });
    h.shared_slots &= !mask;
    h.exclusive_slots &= !mask;
}

unsafe extern "C" fn shm_lock(
    f: *mut sqlite3_file,
    offset: c_int,
    n: c_int,
    flags: c_int,
) -> c_int {
    let h = unsafe { handle(f) };
    let mask = ((1u32 << n) - 1) << offset;
    if flags & SQLITE_SHM_UNLOCK != 0 {
        release(h, mask);
        return SQLITE_OK;
    }
    let exclusive = flags & SQLITE_SHM_EXCLUSIVE != 0;
    let (shared_held, exclusive_held) = (h.shared_slots, h.exclusive_slots);
    let free = with(h, |file| {
        let want = |i: &usize| mask & (1 << i) != 0;
        let mut slots = (0..file.slots.len()).filter(want);
        if exclusive {
            if slots.clone().any(|i| {
                let own = (shared_held >> i) & 1;
                exclusive_held & (1 << i) == 0 && file.slots[i] != own as i32
            }) {
                return false;
            }
            slots.for_each(|i| file.slots[i] = -1);
        } else {
            if slots.any(|i| file.slots[i] < 0) {
                return false;
            }
            for i in (0..file.slots.len()).filter(want) {
                if shared_held & (1 << i) == 0 {
                    file.slots[i] += 1;
                }
            }
        }
        true
    });
    if !free {
        return SQLITE_BUSY;
    }
    if exclusive {
        h.exclusive_slots |= mask;
        h.shared_slots &= !mask;
    } else {
        h.shared_slots |= mask;
    }
    SQLITE_OK
}

unsafe extern "C" fn shm_barrier(_: *mut sqlite3_file) {}

unsafe extern "C" fn shm_unmap(f: *mut sqlite3_file, delete: c_int) -> c_int {
    let h = unsafe { handle(f) };
    if !h.shm {
        return SQLITE_OK;
    }
    release(h, u32::MAX);
    h.shm = false;
    with(h, |file| {
        file.shm_open -= 1;
        if file.shm_open == 0 || delete != 0 {
            file.shm.clear();
        }
    });
    SQLITE_OK
}

unsafe extern "C" fn close(f: *mut sqlite3_file) -> c_int {
    unsafe {
        unlock(f, SQLITE_LOCK_NONE);
        shm_unmap(f, 0);
        let h = handle(f);
        let rc = (*(*h.inner).pMethods).xClose.unwrap()(h.inner);
        sqlite3_free(h.inner as *mut c_void);
        let name = Box::from_raw(h.name);
        FILES.with(|files| {
            let mut files = files.borrow_mut();
            if let Some(file) = files.get_mut(&*name) {
                file.open -= 1;
                if file.open == 0 {
                    files.remove(&*name);
                }
            }
        });
        rc
    }
}

static METHODS: sqlite3_io_methods = sqlite3_io_methods {
    iVersion: 2,
    xClose: Some(close),
    xRead: Some(read),
    xWrite: Some(write),
    xTruncate: Some(truncate),
    xSync: Some(sync),
    xFileSize: Some(file_size),
    xLock: Some(lock),
    xUnlock: Some(unlock),
    xCheckReservedLock: Some(check_reserved),
    xFileControl: Some(file_control),
    xSectorSize: Some(sector_size),
    xDeviceCharacteristics: Some(characteristics),
    xShmMap: Some(shm_map),
    xShmLock: Some(shm_lock),
    xShmBarrier: Some(shm_barrier),
    xShmUnmap: Some(shm_unmap),
    xFetch: None,
    xUnfetch: None,
};

unsafe extern "C" fn open(
    vfs: *mut sqlite3_vfs,
    name: sqlite3_filename,
    f: *mut sqlite3_file,
    flags: c_int,
    out_flags: *mut c_int,
) -> c_int {
    unsafe {
        let under = (*vfs).pAppData as *mut sqlite3_vfs;
        let h = handle(f);
        h.base.pMethods = ptr::null();
        let inner = sqlite3_malloc((*under).szOsFile) as *mut sqlite3_file;
        if inner.is_null() {
            return SQLITE_NOMEM;
        }
        ptr::write_bytes(inner as *mut u8, 0, (*under).szOsFile as usize);
        let rc = (*under).xOpen.unwrap()(under, name, inner, flags, out_flags);
        if rc != SQLITE_OK {
            sqlite3_free(inner as *mut c_void);
            return rc;
        }
        // A temporary file has no name and is never shared.
        let key = if name.is_null() {
            format!("\0{}", f as usize).into_bytes()
        } else {
            CStr::from_ptr(name as *const c_char).to_bytes().to_vec()
        };
        FILES.with(|files| files.borrow_mut().entry(key.clone()).or_default().open += 1);
        h.inner = inner;
        h.name = Box::into_raw(Box::new(key));
        (h.level, h.shm, h.shared_slots, h.exclusive_slots) = (SQLITE_LOCK_NONE, false, 0, 0);
        h.base.pMethods = &METHODS;
        SQLITE_OK
    }
}

/// Registers the file system, once.
pub fn register() -> c_int {
    thread_local!(static DONE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) });
    if DONE.get() {
        return SQLITE_OK;
    }
    unsafe {
        let under = sqlite3_vfs_find(c"unix-none".as_ptr());
        if under.is_null() {
            return SQLITE_ERROR;
        }
        let mut vfs = Box::new(*under);
        vfs.zName = NAME.as_ptr();
        vfs.pNext = ptr::null_mut();
        vfs.pAppData = under as *mut c_void;
        vfs.szOsFile = std::mem::size_of::<Handle>() as c_int;
        vfs.xOpen = Some(open);
        let rc = sqlite3_vfs_register(Box::into_raw(vfs), 0);
        DONE.set(rc == SQLITE_OK);
        rc
    }
}
