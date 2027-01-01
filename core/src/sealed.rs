//! The sealed files of sync (ADR 0013): compressed, encrypted with XChaCha20-Poly1305 under a key
//! derived from the password with Argon2id. internal/sync/sealed.go calls this.

use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use flate2::{Compression, Crc, read::MultiGzDecoder, write::GzEncoder};
use std::io::{Read, Write};

const MAGIC: &[u8] = b"GLSY";
const FORMAT: u8 = 1;
const HEADER: usize = 6; // magic, format, kind
const NONCE: usize = 24;
const TAG: usize = 16;
const KEY: usize = 32;
const MAX_PLAIN: u64 = 1 << 30;

/// Why a file could not be opened. The numbers are what sealed.go reads.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Refused {
    TooShort = 1,
    NotSync = 2,
    Newer = 3,
    UnknownFormat = 4,
    Corrupt = 5,
}

/// What is authenticated beside the text, so that a file cannot be renamed, moved to another
/// device's folder or given another kind without being refused.
fn aad(header: &[u8], device: &[u8], seq: u64) -> Vec<u8> {
    [header, device, &[0], &seq.to_be_bytes()].concat()
}

/// Compresses plain. Data that does not compress (pictures, most of a book) is stored in the
/// largest blocks there are, so that a piece of a large file does not outgrow what transports take.
fn gzip(plain: &[u8]) -> Option<Vec<u8>> {
    const BLOCK: usize = 0xffff;
    let mut z = GzEncoder::new(Vec::new(), Compression::default());
    z.write_all(plain).ok()?;
    let z = z.finish().ok()?;
    if z.len() <= plain.len() + (plain.len() / BLOCK + 1) * 5 + 18 {
        return Some(z);
    }
    let mut out = vec![0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 0xff];
    let mut blocks = plain.chunks(BLOCK).peekable();
    while let Some(block) = blocks.next() {
        let n = block.len() as u16;
        out.push(blocks.peek().is_none() as u8);
        out.extend_from_slice(&n.to_le_bytes());
        out.extend_from_slice(&(!n).to_le_bytes());
        out.extend_from_slice(block);
    }
    let mut crc = Crc::new();
    crc.update(plain);
    out.extend_from_slice(&crc.sum().to_le_bytes());
    out.extend_from_slice(&(plain.len() as u32).to_le_bytes());
    Some(out)
}

/// The nonce must be random and never used twice with one key.
pub fn seal(
    key: &[u8; KEY],
    nonce: &[u8; NONCE],
    kind: u8,
    device: &[u8],
    seq: u64,
    plain: &[u8],
) -> Option<Vec<u8>> {
    let z = gzip(plain)?;
    let mut out = [MAGIC, &[FORMAT, kind]].concat();
    let sealed = XChaCha20Poly1305::new(&(*key).into())
        .encrypt(
            &XNonce::from(*nonce),
            Payload {
                msg: &z,
                aad: &aad(&out, device, seq),
            },
        )
        .ok()?;
    out.extend_from_slice(nonce);
    out.extend_from_slice(&sealed);
    Some(out)
}

pub fn open(
    key: &[u8; KEY],
    data: &[u8],
    kind: u8,
    device: &[u8],
    seq: u64,
) -> Result<Vec<u8>, Refused> {
    if data.len() < HEADER + NONCE + TAG {
        return Err(Refused::TooShort);
    }
    let (header, rest) = data.split_at(HEADER);
    if &header[..4] != MAGIC || header[5] != kind {
        return Err(Refused::NotSync);
    }
    if header[4] != FORMAT {
        return Err(if header[4] > FORMAT {
            Refused::Newer
        } else {
            Refused::UnknownFormat
        });
    }
    let (nonce, sealed) = rest.split_at(NONCE);
    let nonce: [u8; NONCE] = nonce.try_into().map_err(|_| Refused::Corrupt)?;
    let z = XChaCha20Poly1305::new(&(*key).into())
        .decrypt(
            &XNonce::from(nonce),
            Payload {
                msg: sealed,
                aad: &aad(header, device, seq),
            },
        )
        .map_err(|_| Refused::Corrupt)?;
    let mut out = Vec::new();
    MultiGzDecoder::new(&z[..])
        .take(MAX_PLAIN + 1)
        .read_to_end(&mut out)
        .map_err(|_| Refused::Corrupt)?;
    if out.len() as u64 > MAX_PLAIN {
        return Err(Refused::Corrupt);
    }
    Ok(out)
}

/// Argon2id. None if the settings are not usable or the memory is not there.
pub fn derive(
    password: &[u8],
    salt: &[u8],
    time: u32,
    memory_kib: u32,
    threads: u32,
) -> Option<[u8; KEY]> {
    let params = Params::new(memory_kib, time, threads, Some(KEY)).ok()?;
    let mut key = [0; KEY];
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into(password, salt, &mut key)
        .ok()?;
    Some(key)
}

/// # Safety
/// p and n are a live buffer, or n is 0.
unsafe fn bytes<'a>(p: *const u8, n: usize) -> &'a [u8] {
    if n == 0 {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(p, n) }
    }
}

fn hand_over(b: Vec<u8>, n: &mut usize) -> *mut u8 {
    *n = b.len();
    Box::into_raw(b.into_boxed_slice()) as *mut u8
}

/// key is 32 bytes and nonce 24. Returns the sealed file, its size in *out_len, to be freed with
/// gc_sealed_free; null on failure.
///
/// # Safety
/// The pointers and lengths are live buffers, and out_len can be written.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gc_seal(
    key: *const u8,
    nonce: *const u8,
    kind: u8,
    device: *const u8,
    device_len: usize,
    seq: u64,
    plain: *const u8,
    plain_len: usize,
    out_len: *mut usize,
) -> *mut u8 {
    let (key, nonce, device, plain) = unsafe {
        (
            &*(key as *const [u8; KEY]),
            &*(nonce as *const [u8; NONCE]),
            bytes(device, device_len),
            bytes(plain, plain_len),
        )
    };
    match seal(key, nonce, kind, device, seq, plain) {
        Some(b) => hand_over(b, unsafe { &mut *out_len }),
        None => std::ptr::null_mut(),
    }
}

/// Returns the text, as gc_seal does, or null with why in *refused.
///
/// # Safety
/// As for gc_seal; refused can be written.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gc_unseal(
    key: *const u8,
    data: *const u8,
    data_len: usize,
    kind: u8,
    device: *const u8,
    device_len: usize,
    seq: u64,
    out_len: *mut usize,
    refused: *mut u32,
) -> *mut u8 {
    let (key, data, device) = unsafe {
        (
            &*(key as *const [u8; KEY]),
            bytes(data, data_len),
            bytes(device, device_len),
        )
    };
    match open(key, data, kind, device, seq) {
        Ok(b) => hand_over(b, unsafe { &mut *out_len }),
        Err(why) => {
            unsafe { *refused = why as u32 };
            std::ptr::null_mut()
        }
    }
}

/// Writes the 32-byte key to out and returns true.
///
/// # Safety
/// The pointers and lengths are live buffers, and out is 32 bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gc_derive_key(
    password: *const u8,
    password_len: usize,
    salt: *const u8,
    salt_len: usize,
    time: u32,
    memory_kib: u32,
    threads: u32,
    out: *mut u8,
) -> bool {
    let (password, salt) = unsafe { (bytes(password, password_len), bytes(salt, salt_len)) };
    match derive(password, salt, time, memory_kib, threads) {
        Some(key) => {
            unsafe { std::ptr::copy_nonoverlapping(key.as_ptr(), out, KEY) };
            true
        }
        None => false,
    }
}

/// # Safety
/// p and n came from gc_seal or gc_unseal.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gc_sealed_free(p: *mut u8, n: usize) {
    if !p.is_null() {
        drop(unsafe { Box::from_raw(std::ptr::slice_from_raw_parts_mut(p, n)) });
    }
}
