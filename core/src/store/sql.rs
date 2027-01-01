//! Statements on the connection the app's driver holds (db.rs).

use super::value::{Row, Val};
use rusqlite::ffi::*;
use std::ffi::{CStr, c_char, c_int};
use std::ptr;

pub struct Conn(pub *mut sqlite3);

struct Statement(*mut sqlite3_stmt);

impl Drop for Statement {
    fn drop(&mut self) {
        unsafe { sqlite3_finalize(self.0) };
    }
}

impl Conn {
    fn error(&self, rc: c_int) -> String {
        unsafe { crate::db::message(self.0, rc) }
    }

    fn prepare(&self, sql: &str, args: &[Val]) -> Result<Statement, String> {
        let mut st = ptr::null_mut();
        let rc = unsafe {
            sqlite3_prepare_v2(
                self.0,
                sql.as_ptr() as *const c_char,
                sql.len() as c_int,
                &mut st,
                ptr::null_mut(),
            )
        };
        if rc != SQLITE_OK {
            return Err(self.error(rc));
        }
        let st = Statement(st);
        for (i, a) in args.iter().enumerate() {
            let i = i as c_int + 1;
            let rc = unsafe {
                match a {
                    Val::Null => sqlite3_bind_null(st.0, i),
                    Val::Int(v) => sqlite3_bind_int64(st.0, i, *v),
                    Val::Real(v) => sqlite3_bind_double(st.0, i, *v),
                    Val::Text(s) => sqlite3_bind_text(
                        st.0,
                        i,
                        s.as_ptr() as *const c_char,
                        s.len() as c_int,
                        SQLITE_TRANSIENT(),
                    ),
                    Val::Blob(b) => sqlite3_bind_blob(
                        st.0,
                        i,
                        b.as_ptr() as *const _,
                        b.len() as c_int,
                        SQLITE_TRANSIENT(),
                    ),
                }
            };
            if rc != SQLITE_OK {
                return Err(self.error(rc));
            }
        }
        Ok(st)
    }

    /// Runs a statement and returns how many rows it changed.
    pub fn run(&self, sql: &str, args: &[Val]) -> Result<i64, String> {
        let st = self.prepare(sql, args)?;
        loop {
            match unsafe { sqlite3_step(st.0) } {
                SQLITE_ROW => continue,
                SQLITE_DONE => return Ok(unsafe { sqlite3_changes64(self.0) }),
                rc => return Err(self.error(rc)),
            }
        }
    }

    pub fn query(&self, sql: &str, args: &[Val]) -> Result<Vec<Row>, String> {
        let st = self.prepare(sql, args)?;
        let mut out = Vec::new();
        loop {
            match unsafe { sqlite3_step(st.0) } {
                SQLITE_ROW => {}
                SQLITE_DONE => return Ok(out),
                rc => return Err(self.error(rc)),
            }
            let mut row = Row::default();
            for i in 0..unsafe { sqlite3_column_count(st.0) } {
                unsafe {
                    let name = CStr::from_ptr(sqlite3_column_name(st.0, i)).to_string_lossy();
                    let bytes = |p: *const u8| {
                        let n = sqlite3_column_bytes(st.0, i) as usize;
                        if n == 0 {
                            Vec::new()
                        } else {
                            std::slice::from_raw_parts(p, n).to_vec()
                        }
                    };
                    let v = match sqlite3_column_type(st.0, i) {
                        SQLITE_INTEGER => Val::Int(sqlite3_column_int64(st.0, i)),
                        SQLITE_FLOAT => Val::Real(sqlite3_column_double(st.0, i)),
                        SQLITE_TEXT => {
                            let p = sqlite3_column_text(st.0, i);
                            Val::Text(String::from_utf8_lossy(&bytes(p)).into_owned())
                        }
                        SQLITE_BLOB => {
                            let p = sqlite3_column_blob(st.0, i) as *const u8;
                            Val::Blob(bytes(p))
                        }
                        _ => Val::Null,
                    };
                    row.set(&name, v);
                }
            }
            out.push(row);
        }
    }
}
