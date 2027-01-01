//! Windows Credential Manager, with the target name, user name and persistence go-keyring used.

use std::ffi::c_void;
use std::ptr::{null, null_mut};

const GENERIC: u32 = 1;
const LOCAL_MACHINE: u32 = 2;
const NOT_FOUND: i32 = 1168;

#[repr(C)]
struct FileTime {
    low: u32,
    high: u32,
}

#[repr(C)]
struct Credential {
    flags: u32,
    kind: u32,
    target: *const u16,
    comment: *const u16,
    written: FileTime,
    size: u32,
    blob: *const u8,
    persist: u32,
    attribute_count: u32,
    attributes: *const c_void,
    alias: *const u16,
    user: *const u16,
}

#[link(name = "advapi32")]
unsafe extern "system" {
    fn CredReadW(target: *const u16, kind: u32, flags: u32, out: *mut *mut Credential) -> i32;
    fn CredWriteW(credential: *const Credential, flags: u32) -> i32;
    fn CredDeleteW(target: *const u16, kind: u32, flags: u32) -> i32;
    fn CredFree(buffer: *mut c_void);
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

fn target(service: &str, name: &str) -> Vec<u16> {
    wide(&format!("{service}:{name}"))
}

/// The last error, unless it is that there is no such entry.
fn failed() -> Result<(), String> {
    let e = std::io::Error::last_os_error();
    if e.raw_os_error() == Some(NOT_FOUND) {
        return Ok(());
    }
    Err(e.to_string())
}

pub fn get(service: &str, name: &str) -> Result<Option<String>, String> {
    let target = target(service, name);
    let mut found: *mut Credential = null_mut();
    // SAFETY: target ends in NUL, and found is freed below once it has been read.
    unsafe {
        if CredReadW(target.as_ptr(), GENERIC, 0, &mut found) == 0 {
            return failed().map(|()| None);
        }
        let c = &*found;
        let blob = if c.size == 0 {
            Vec::new()
        } else {
            std::slice::from_raw_parts(c.blob, c.size as usize).to_vec()
        };
        CredFree(found.cast());
        String::from_utf8(blob)
            .map(Some)
            .map_err(|_| "the saved secret is not text".into())
    }
}

pub fn set(service: &str, name: &str, value: &str) -> Result<(), String> {
    // Windows's limit for one entry.
    if value.len() > 2560 {
        return Err("data passed to Set was too big".into());
    }
    let (target, user) = (target(service, name), wide(name));
    let credential = Credential {
        flags: 0,
        kind: GENERIC,
        target: target.as_ptr(),
        comment: null(),
        written: FileTime { low: 0, high: 0 },
        size: value.len() as u32,
        blob: value.as_ptr(),
        persist: LOCAL_MACHINE,
        attribute_count: 0,
        attributes: null(),
        alias: null(),
        user: user.as_ptr(),
    };
    // SAFETY: every pointer in credential outlives the call.
    if unsafe { CredWriteW(&credential, 0) } == 0 {
        return Err(std::io::Error::last_os_error().to_string());
    }
    Ok(())
}

pub fn delete(service: &str, name: &str) -> Result<(), String> {
    let target = target(service, name);
    // SAFETY: target ends in NUL.
    if unsafe { CredDeleteW(target.as_ptr(), GENERIC, 0) } == 0 {
        return failed();
    }
    Ok(())
}
