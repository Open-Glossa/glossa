//! The C interface. Requests and replies are JSON; a reply is {"ok": ...} or {"err": "..."}.
use crate::extract::{self, Passage};
use crate::index::Index;
use serde::Serialize;
use serde_json::{Value, json};
use std::ffi::{CStr, CString, c_char};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;

/// One book read and waiting to be written to an index.
pub struct Book {
    passages: Vec<Passage>,
}

fn text<'a>(p: *const c_char) -> &'a str {
    if p.is_null() {
        return "";
    }
    // SAFETY: Go passes NUL-terminated strings that outlive the call.
    unsafe { CStr::from_ptr(p) }.to_str().unwrap_or("")
}

fn reply<T: Serialize>(f: impl FnOnce() -> Result<T, String>) -> *mut c_char {
    let v = match catch_unwind(AssertUnwindSafe(f)) {
        Ok(Ok(v)) => json!({"ok": v}),
        Ok(Err(e)) => json!({"err": e}),
        Err(_) => json!({"err": "the search index stopped unexpectedly"}),
    };
    // JSON escapes NUL, so this cannot fail.
    CString::new(v.to_string()).unwrap_or_default().into_raw()
}

/// Frees a reply.
///
/// # Safety
/// s must be a reply from this library, not yet freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gc_free(s: *mut c_char) {
    if !s.is_null() {
        drop(unsafe { CString::from_raw(s) })
    }
}

/// Opens an index file, creating it if needed. Returns null and sets *err on failure.
///
/// # Safety
/// path is a C string; err points to a writable pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gc_open(
    path: *const c_char,
    folder: *const c_char,
    err: *mut *mut c_char,
) -> *mut Index {
    let opened = catch_unwind(AssertUnwindSafe(|| {
        Index::open(Path::new(text(path)), text(folder))
    }));
    match opened {
        Ok(Ok(ix)) => Box::into_raw(Box::new(ix)),
        other => {
            let msg = match other {
                Ok(Err(e)) => e,
                _ => "cannot open the index".into(),
            };
            unsafe { *err = reply::<()>(|| Err(msg)) };
            std::ptr::null_mut()
        }
    }
}

/// # Safety
/// ix is from gc_open and not used again.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gc_close(ix: *mut Index) {
    if !ix.is_null() {
        drop(unsafe { Box::from_raw(ix) })
    }
}

/// Reads a book's passages from an EPUB, DOCX, HTML, Markdown or text file.
///
/// # Safety
/// Arguments are C strings; book points to a writable pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gc_read_book(
    path: *const c_char,
    format: *const c_char,
    book: *mut *mut Book,
) -> *mut c_char {
    reply(|| {
        let passages = extract::read_book(Path::new(text(path)), text(format))?;
        unsafe { *book = Box::into_raw(Box::new(Book { passages })) };
        Ok(())
    })
}

/// Makes a book from sections read elsewhere (PDF text is still read in Go).
///
/// # Safety
/// sections is a C string; book points to a writable pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gc_book(sections: *const c_char, book: *mut *mut Book) -> *mut c_char {
    reply(|| {
        let s: Vec<extract::Section> =
            serde_json::from_str(text(sections)).map_err(|e| e.to_string())?;
        unsafe {
            *book = Box::into_raw(Box::new(Book {
                passages: extract::chunk(s),
            }))
        };
        Ok(())
    })
}

/// A book's sections, for the reader, so its paragraph numbers match the index's.
///
/// # Safety
/// Arguments are C strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gc_sections(path: *const c_char, format: *const c_char) -> *mut c_char {
    reply(|| extract::sections(Path::new(text(path)), text(format)))
}

/// # Safety
/// book is from gc_read_book or gc_book, or null, and not used again.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gc_free_book(book: *mut Book) {
    if !book.is_null() {
        drop(unsafe { Box::from_raw(book) })
    }
}

/// Runs one operation on an index. book is used by "put" (null for a file that could not be read)
/// and stays the caller's to free.
///
/// # Safety
/// ix is from gc_open; request is a C string; book is null or from this library.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gc_call(
    ix: *const Index,
    request: *const c_char,
    book: *const Book,
) -> *mut c_char {
    reply(|| {
        let ix = unsafe { ix.as_ref() }.ok_or("no index")?;
        let req: Value = serde_json::from_str(text(request)).map_err(|e| e.to_string())?;
        let book = unsafe { book.as_ref() };
        ix.call(&req, book.map_or(&[][..], |b| &b.passages))
    })
}
