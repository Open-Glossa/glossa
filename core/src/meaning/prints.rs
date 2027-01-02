//! Fingerprints are kept under meaning/<model>/ so a search after a restart does not remake them:
//! one file per Bible (<module>.prints) and one for notes (notes.prints). They are never synced.

use serde::{Deserialize, Serialize};
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;

const MAGIC: &[u8] = b"GLMP1\n";

#[derive(Serialize, Deserialize, PartialEq)]
pub struct Header {
    /// SHA-256 of the model that made them.
    pub model: String,
    /// The Bible's created_at: a reinstalled Bible is fingerprinted again.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub created: i64,
    pub dim: usize,
}

fn is_zero(v: &i64) -> bool {
    *v == 0
}

/// Reads a fingerprint file, calling each for every record. None is a file that is missing, stale
/// or damaged, which is made again.
pub fn read<T>(
    path: &Path,
    want: &Header,
    each: impl Fn(&mut dyn Read) -> std::io::Result<T>,
) -> Result<Option<Vec<T>>, String> {
    let file = match fs::File::open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("meaning: {}: {e}", path.display())),
    };
    let mut r = BufReader::new(file);
    let mut magic = [0; 6];
    let mut line = Vec::new();
    if r.read_exact(&mut magic).is_err()
        || magic != MAGIC
        || r.read_until(b'\n', &mut line).is_err()
        || serde_json::from_slice::<Header>(&line).ok().as_ref() != Some(want)
    {
        return Ok(None);
    }
    let mut out = Vec::new();
    loop {
        match r.fill_buf() {
            Ok([]) => return Ok(Some(out)),
            Ok(_) => {}
            Err(_) => return Ok(None),
        }
        match each(&mut r) {
            Ok(t) => out.push(t),
            Err(_) => return Ok(None),
        }
    }
}

pub fn array<const N: usize>(r: &mut dyn Read) -> std::io::Result<[u8; N]> {
    let mut b = [0; N];
    r.read_exact(&mut b)?;
    Ok(b)
}

pub fn vector(r: &mut dyn Read, dim: usize) -> std::io::Result<Vec<i8>> {
    let mut b = vec![0; dim];
    r.read_exact(&mut b)?;
    Ok(b.into_iter().map(|x| x as i8).collect())
}

pub fn bytes(v: &[i8]) -> impl Iterator<Item = u8> {
    v.iter().map(|&x| x as u8)
}

/// Writes to a temporary file first, so a crash never leaves half a file.
pub fn write(path: &Path, header: &Header, body: &[u8]) -> Result<(), String> {
    let fail = |e: std::io::Error| format!("meaning: {}: {e}", path.display());
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(fail)?;
    }
    let part = path.with_extension("prints.part");
    let written = fs::File::create(&part).and_then(|mut f| {
        f.write_all(MAGIC)?;
        f.write_all(&serde_json::to_vec(header).unwrap_or_default())?;
        f.write_all(b"\n")?;
        f.write_all(body)?;
        drop(f);
        fs::rename(&part, path)
    });
    if written.is_err() {
        let _ = fs::remove_file(&part);
    }
    written.map_err(fail)
}

/// A unit vector kept in 8 bits: 127 stands for 1.
pub fn quantize(v: &[f32]) -> Vec<i8> {
    v.iter()
        .map(|&x| (f64::from(x) * 127.0).round() as i8)
        .collect()
}

pub fn dot(a: &[i8], b: &[i8]) -> f64 {
    let sum: i32 = a
        .iter()
        .zip(b)
        .map(|(&a, &b)| i32::from(a) * i32::from(b))
        .sum();
    f64::from(sum) / (127.0 * 127.0)
}
