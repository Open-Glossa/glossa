//! The C interface under the app's "sqlite" database/sql driver (internal/sqldriver/rust.go), so
//! that every database in the process is opened by this library's one SQLite.
//!
//! Arguments and rows cross as bytes. A value is a tag (0 null, 1 integer, 2 real, 3 text, 4 blob)
//! and then, little-endian: 8 bytes for a number, or a u32 length and the bytes.

use rusqlite::ffi::*;
use std::ffi::{CStr, CString, c_char, c_int};
use std::ptr;

const BATCH_ROWS: u32 = 128;
const BATCH_BYTES: usize = 256 * 1024;

pub struct Db(*mut sqlite3);

impl Db {
    pub(crate) fn handle(&self) -> *mut sqlite3 {
        self.0
    }
}

/// A prepared script: its first statement, kept, and the text after it.
pub struct Stmt {
    db: *mut sqlite3,
    sql: CString,
    first: *mut sqlite3_stmt,
    tail: usize,
    /// The statement rows are being read from.
    current: *mut sqlite3_stmt,
    out: Vec<u8>,
    failed: Option<String>,
    done: bool,
}

/// The message modernc.org/sqlite gave, which the app used before.
pub(crate) unsafe fn message(db: *mut sqlite3, rc: c_int) -> String {
    let str = unsafe { CStr::from_ptr(sqlite3_errstr(rc)) }.to_string_lossy();
    let busy = if rc & 0xff == SQLITE_BUSY {
        " (SQLITE_BUSY)"
    } else {
        ""
    };
    if db.is_null() {
        return format!("{str} ({rc}){busy}");
    }
    let code = unsafe { sqlite3_extended_errcode(db) };
    let msg = unsafe { CStr::from_ptr(sqlite3_errmsg(db)) }.to_string_lossy();
    if code & 0xff != rc & 0xff || msg == str {
        return format!("{str} ({rc}){busy}");
    }
    format!("{str}: {msg} ({code}){busy}")
}

fn c_message(s: String) -> *mut c_char {
    CString::new(s.replace('\0', " "))
        .unwrap_or_default()
        .into_raw()
}

/// Opens path, which may be a "file:" URI. Returns null and sets *err on failure.
///
/// # Safety
/// path is a C string; err points to a writable pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gc_db_open(path: *const c_char, err: *mut *mut c_char) -> *mut Db {
    let mut db = ptr::null_mut();
    let flags =
        SQLITE_OPEN_READWRITE | SQLITE_OPEN_CREATE | SQLITE_OPEN_URI | SQLITE_OPEN_FULLMUTEX;
    #[cfg(not(target_os = "wasi"))]
    let mut rc = unsafe { sqlite3_open_v2(path, &mut db, flags, ptr::null()) };
    #[cfg(target_os = "wasi")]
    let mut rc = match crate::webvfs::register() {
        SQLITE_OK => unsafe { sqlite3_open_v2(path, &mut db, flags, crate::webvfs::NAME.as_ptr()) },
        rc => rc,
    };
    if rc == SQLITE_OK {
        // The bundled SQLite turns foreign keys on by default; a connection asks for them.
        rc = unsafe {
            sqlite3_exec(
                db,
                c"PRAGMA foreign_keys=0".as_ptr(),
                None,
                ptr::null_mut(),
                ptr::null_mut(),
            )
        };
    }
    if rc != SQLITE_OK {
        unsafe {
            *err = c_message(message(db, rc));
            sqlite3_close(db);
        }
        return ptr::null_mut();
    }
    Box::into_raw(Box::new(Db(db)))
}

/// # Safety
/// db came from gc_db_open and is not used again; its statements are finalized first.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gc_db_close(db: *mut Db) {
    let db = unsafe { Box::from_raw(db) };
    unsafe { sqlite3_close(db.0) };
}

/// Stops the statement running on db. Safe from any thread while db is open.
///
/// # Safety
/// db came from gc_db_open and is open.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gc_db_interrupt(db: *const Db) {
    unsafe { sqlite3_interrupt((*db).0) };
}

/// # Safety
/// db is open.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gc_db_autocommit(db: *const Db) -> c_int {
    unsafe { sqlite3_get_autocommit((*db).0) }
}

/// Runs a request of internal/store on db (store/mod.rs). The reply stays valid until freed with
/// gc_free.
///
/// # Safety
/// db is open and not in use by another thread; request points to len bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gc_store(db: *const Db, request: *const u8, len: usize) -> *mut c_char {
    let db = unsafe { (*db).0 };
    let request = unsafe { std::slice::from_raw_parts(request, len) };
    let run = std::panic::AssertUnwindSafe(|| crate::store::call(db, request));
    let reply = std::panic::catch_unwind(run)
        .unwrap_or_else(|_| r#"{"err":"saving stopped unexpectedly"}"#.into());
    // JSON escapes NUL, so this cannot fail.
    CString::new(reply).unwrap_or_default().into_raw()
}

/// Prepares the first statement of sql. Returns null and sets *err on failure.
///
/// # Safety
/// db is open; sql points to len bytes; err points to a writable pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gc_db_prepare(
    db: *const Db,
    sql: *const u8,
    len: usize,
    err: *mut *mut c_char,
) -> *mut Stmt {
    let db = unsafe { (*db).0 };
    let bytes = unsafe { std::slice::from_raw_parts(sql, len) };
    let Ok(sql) = CString::new(bytes) else {
        unsafe { *err = c_message("the statement holds a zero byte".into()) };
        return ptr::null_mut();
    };
    let mut s = Box::new(Stmt {
        db,
        sql,
        first: ptr::null_mut(),
        tail: 0,
        current: ptr::null_mut(),
        out: Vec::new(),
        failed: None,
        done: true,
    });
    match unsafe { compile(db, &s.sql, 0) } {
        Ok((first, tail)) => (s.first, s.tail) = (first, tail),
        Err(e) => {
            unsafe { *err = c_message(e) };
            return ptr::null_mut();
        }
    }
    Box::into_raw(s)
}

/// # Safety
/// s came from gc_db_prepare and is not used again.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gc_db_finalize(s: *mut Stmt) {
    let mut s = unsafe { Box::from_raw(s) };
    unsafe {
        reset(&mut s);
        sqlite3_finalize(s.first);
    }
}

/// Compiles the statement that starts at byte from, and says where the next one starts. A null
/// statement means there is none left.
unsafe fn compile(
    db: *mut sqlite3,
    sql: &CStr,
    mut from: usize,
) -> Result<(*mut sqlite3_stmt, usize), String> {
    let all = sql.to_bytes_with_nul();
    loop {
        let mut st = ptr::null_mut();
        let mut tail: *const c_char = ptr::null();
        let start = all[from..].as_ptr() as *const c_char;
        let rc = unsafe {
            sqlite3_prepare_v2(db, start, (all.len() - from) as c_int, &mut st, &mut tail)
        };
        if rc != SQLITE_OK {
            return Err(unsafe { message(db, rc) });
        }
        let next = tail as usize - all.as_ptr() as usize;
        // A comment or a stray semicolon compiles to nothing.
        if !st.is_null() || next >= all.len() - 1 || next == from {
            return Ok((st, next));
        }
        from = next;
    }
}

struct Value<'a> {
    name: &'a [u8],
    tag: u8,
    bytes: &'a [u8],
}

/// Arguments: a u32 count, then for each a u16 name length, the name and the value.
fn arguments(mut b: &[u8]) -> Vec<Value<'_>> {
    fn take<'a>(b: &mut &'a [u8], n: usize) -> &'a [u8] {
        let (head, rest) = b.split_at(n);
        *b = rest;
        head
    }
    if b.is_empty() {
        return Vec::new();
    }
    let count = u32::from_le_bytes(take(&mut b, 4).try_into().unwrap());
    (0..count)
        .map(|_| {
            let n = u16::from_le_bytes(take(&mut b, 2).try_into().unwrap()) as usize;
            let name = take(&mut b, n);
            let tag = take(&mut b, 1)[0];
            let len = match tag {
                1 | 2 => 8,
                3 | 4 => u32::from_le_bytes(take(&mut b, 4).try_into().unwrap()) as usize,
                _ => 0,
            };
            Value {
                name,
                tag,
                bytes: take(&mut b, len),
            }
        })
        .collect()
}

unsafe fn bind(db: *mut sqlite3, st: *mut sqlite3_stmt, args: &[Value]) -> Result<(), String> {
    let n = unsafe { sqlite3_bind_parameter_count(st) };
    for i in 1..=n {
        let p = unsafe { sqlite3_bind_parameter_name(st, i) };
        let name = if p.is_null() {
            &[][..]
        } else {
            unsafe { CStr::from_ptr(p) }.to_bytes()
        };
        // By name (without its first character), else by position.
        let mut at = None;
        let mut position = i as usize;
        if !name.is_empty() {
            let digits = std::str::from_utf8(&name[1..])
                .ok()
                .and_then(|d| d.parse::<usize>().ok());
            position = match name[0] {
                b'?' | b'$' => digits.unwrap_or(0),
                _ => 0,
            };
            at = args.iter().position(|a| a.name == &name[1..]);
        }
        if position >= 1 && position <= args.len() {
            at = Some(at.map_or(position - 1, |k: usize| k.min(position - 1)));
        }
        let Some(a) = at.map(|k| &args[k]) else {
            if name.is_empty() {
                return Err(format!("missing argument with index {i}"));
            }
            return Err(format!(
                "missing named argument {:?}",
                String::from_utf8_lossy(&name[1..])
            ));
        };
        let len = a.bytes.len() as c_int;
        let data = a.bytes.as_ptr();
        let rc = unsafe {
            match a.tag {
                1 => sqlite3_bind_int64(st, i, i64::from_le_bytes(a.bytes.try_into().unwrap())),
                2 => sqlite3_bind_double(st, i, f64::from_le_bytes(a.bytes.try_into().unwrap())),
                3 => sqlite3_bind_text(st, i, data as *const c_char, len, SQLITE_TRANSIENT()),
                4 => sqlite3_bind_blob(st, i, data as *const _, len, SQLITE_TRANSIENT()),
                _ => sqlite3_bind_null(st, i),
            }
        };
        if rc != SQLITE_OK {
            return Err(unsafe { message(db, rc) });
        }
    }
    Ok(())
}

/// Ends any run of s and readies its first statement for the next.
unsafe fn reset(s: &mut Stmt) {
    unsafe {
        if !s.current.is_null() && s.current != s.first {
            sqlite3_finalize(s.current);
        }
        if !s.first.is_null() {
            sqlite3_reset(s.first);
            sqlite3_clear_bindings(s.first);
        }
    }
    s.current = ptr::null_mut();
    s.failed = None;
    s.done = true;
}

unsafe fn finish(s: &mut Stmt, st: *mut sqlite3_stmt) -> Result<(), String> {
    loop {
        match unsafe { sqlite3_step(st) } {
            SQLITE_ROW => continue,
            SQLITE_DONE => return Ok(()),
            rc => return Err(unsafe { message(s.db, rc) }),
        }
    }
}

/// Whether sql holds only space, semicolons and comments.
fn blank(mut sql: &[u8]) -> bool {
    loop {
        sql = match sql {
            [] => return true,
            [c, rest @ ..] if c.is_ascii_whitespace() || *c == b';' => rest,
            [b'-', b'-', rest @ ..] => match rest.iter().position(|c| *c == b'\n') {
                Some(i) => &rest[i..],
                None => return true,
            },
            [b'/', b'*', rest @ ..] => match rest.windows(2).position(|w| w == b"*/") {
                Some(i) => &rest[i + 2..],
                None => return true,
            },
            _ => return false,
        };
    }
}

/// Runs every statement of the script but the last, and leaves that one bound in s.current.
unsafe fn start(s: &mut Stmt, args: &[Value]) -> Result<(), String> {
    unsafe { reset(s) };
    let (mut st, mut tail) = (s.first, s.tail);
    while !st.is_null() {
        s.current = st;
        unsafe { bind(s.db, st, args)? };
        // A statement can be compiled only after the ones before it have run. The last one is left
        // to the caller, so that its rows are not lost to a comment after it.
        if blank(&s.sql.to_bytes()[tail.min(s.sql.to_bytes().len())..]) {
            break;
        }
        unsafe { finish(s, st)? };
        let (next, after) = unsafe { compile(s.db, &s.sql, tail)? };
        if next.is_null() {
            if st != s.first {
                unsafe { sqlite3_finalize(st) };
            }
            s.current = ptr::null_mut();
            break;
        }
        if st != s.first {
            unsafe { sqlite3_finalize(st) };
        }
        (st, tail) = (next, after);
        s.current = st;
    }
    Ok(())
}

/// Runs the script to its end. Returns null and sets the counts, or the error.
///
/// # Safety
/// s is open; args points to len bytes; rowid and changes are writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gc_db_exec(
    s: *mut Stmt,
    args: *const u8,
    len: usize,
    rowid: *mut i64,
    changes: *mut i64,
) -> *mut c_char {
    let s = unsafe { &mut *s };
    let args = arguments(if len == 0 {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(args, len) }
    });
    let run = unsafe { start(s, &args) }.and_then(|()| {
        let st = s.current;
        if st.is_null() {
            Ok(())
        } else {
            unsafe { finish(s, st) }
        }
    });
    let out = match run {
        Ok(()) => {
            unsafe {
                *rowid = sqlite3_last_insert_rowid(s.db);
                *changes = sqlite3_changes64(s.db);
            }
            ptr::null_mut()
        }
        Err(e) => c_message(e),
    };
    unsafe { reset(s) };
    out
}

/// Starts reading rows. *columns gets the number of columns, then each name as a u32 length and
/// bytes; it stays valid until the next call on s.
///
/// # Safety
/// As gc_db_exec; columns and columns_len are writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gc_db_query(
    s: *mut Stmt,
    args: *const u8,
    len: usize,
    columns: *mut *const u8,
    columns_len: *mut usize,
) -> *mut c_char {
    let s = unsafe { &mut *s };
    let args = arguments(if len == 0 {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(args, len) }
    });
    if let Err(e) = unsafe { start(s, &args) } {
        unsafe { reset(s) };
        return c_message(e);
    }
    s.done = s.current.is_null();
    s.out.clear();
    let n = if s.done {
        0
    } else {
        unsafe { sqlite3_column_count(s.current) }
    };
    s.out.extend((n as u32).to_le_bytes());
    for i in 0..n {
        let name = unsafe { CStr::from_ptr(sqlite3_column_name(s.current, i)) }.to_bytes();
        s.out.extend((name.len() as u32).to_le_bytes());
        s.out.extend(name);
    }
    unsafe {
        *columns = s.out.as_ptr();
        *columns_len = s.out.len();
    }
    ptr::null_mut()
}

unsafe fn put_row(out: &mut Vec<u8>, st: *mut sqlite3_stmt) {
    for i in 0..unsafe { sqlite3_column_count(st) } {
        unsafe {
            match sqlite3_column_type(st, i) {
                SQLITE_INTEGER => {
                    out.push(1);
                    out.extend(sqlite3_column_int64(st, i).to_le_bytes());
                }
                SQLITE_FLOAT => {
                    out.push(2);
                    out.extend(sqlite3_column_double(st, i).to_le_bytes());
                }
                kind @ (SQLITE_TEXT | SQLITE_BLOB) => {
                    let (tag, p) = if kind == SQLITE_TEXT {
                        (3, sqlite3_column_text(st, i))
                    } else {
                        (4, sqlite3_column_blob(st, i) as *const u8)
                    };
                    let n = sqlite3_column_bytes(st, i) as usize;
                    out.push(tag);
                    out.extend((n as u32).to_le_bytes());
                    if n > 0 {
                        out.extend(std::slice::from_raw_parts(p, n));
                    }
                }
                _ => out.push(0),
            }
        }
    }
}

/// Reads the next rows into *rows: a u32 count and their values. A count of 0 is the end. An error
/// is returned after the rows that came before it.
///
/// # Safety
/// s is open and was queried; rows and rows_len are writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gc_db_rows(
    s: *mut Stmt,
    rows: *mut *const u8,
    rows_len: *mut usize,
) -> *mut c_char {
    let s = unsafe { &mut *s };
    s.out.clear();
    s.out.extend(0u32.to_le_bytes());
    let mut n = 0u32;
    while !s.done && n < BATCH_ROWS && s.out.len() < BATCH_BYTES {
        match unsafe { sqlite3_step(s.current) } {
            SQLITE_ROW => {
                unsafe { put_row(&mut s.out, s.current) };
                n += 1;
            }
            SQLITE_DONE => s.done = true,
            rc => {
                s.failed = Some(unsafe { message(s.db, rc) });
                s.done = true;
            }
        }
    }
    if n == 0
        && let Some(e) = s.failed.take()
    {
        return c_message(e);
    }
    s.out[..4].copy_from_slice(&n.to_le_bytes());
    unsafe {
        *rows = s.out.as_ptr();
        *rows_len = s.out.len();
    }
    ptr::null_mut()
}

/// Ends the reading of rows, releasing the statement's hold on the database.
///
/// # Safety
/// s is open.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gc_db_reset(s: *mut Stmt) {
    unsafe { reset(&mut *s) };
}
