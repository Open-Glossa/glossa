//! Blobs are large files (books, Bible modules, pictures) kept in the synced copy's blobs/ directory,
//! named by the SHA-256 of the plain file and encrypted with the copy's key (ADR 0013).
//!
//! A blob is a run of chunk files, `<sha>.000000.c`, `<sha>.000001.c`, ..., each at most one chunk
//! of the plain file, compressed and encrypted on its own, then one manifest, `<sha>.m`, written
//! last. The manifest is what makes the blob exist: a reader that finds no manifest sees nothing, so
//! an upload cut short is never mistaken for a whole blob, and the next attempt finishes it. Memory
//! stays at about one chunk whatever the file's size. The manifest lists the hash of every chunk, so
//! a chunk that is missing, cut short, altered or swapped for another is refused, and the finished
//! file is checked against the blob's name before it is put in place.

use super::task::{Fault, Host, Res};
use crate::sealed;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

const KIND_BLOB: u8 = b'B';
const KIND_MANIFEST: u8 = b'M';
const FORMAT: i64 = 1;
pub const MAX_CHUNK: usize = 64 << 20;

pub type Key = [u8; 32];

#[derive(Serialize, Deserialize)]
struct Manifest {
    format: i64,
    sha256: String,
    size: i64,
    chunk_size: i64,
    // A blob of no bytes has no chunks, and is written as null.
    chunks: Option<Vec<String>>,
}

impl Manifest {
    fn chunks(&self) -> &[String] {
        self.chunks.as_deref().unwrap_or_default()
    }

    fn valid(&self, sha: &str) -> bool {
        if self.format != FORMAT
            || self.sha256 != sha
            || self.size < 0
            || self.chunk_size < 1
            || self.chunk_size > MAX_CHUNK as i64
        {
            return false;
        }
        let want = self.size / self.chunk_size + i64::from(self.size % self.chunk_size != 0);
        self.chunks().len() as i64 == want && self.chunks().iter().all(|c| is_sha(c))
    }
}

fn is_sha(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f'))
}

fn hex(digest: impl AsRef<[u8]>) -> String {
    digest.as_ref().iter().map(|b| format!("{b:02x}")).collect()
}

fn sum(b: &[u8]) -> String {
    hex(Sha256::digest(b))
}

fn short(sha: &str) -> &str {
    sha.get(..12).unwrap_or(sha)
}

fn manifest_name(sha: &str) -> String {
    format!("blobs/{sha}.m")
}

fn chunk_name(sha: &str, i: usize) -> String {
    format!("blobs/{sha}.{i:06}.c")
}

fn changed() -> Fault {
    Fault::new("changed", "")
}

fn seal(key: &Key, kind: u8, sha: &str, seq: usize, plain: &[u8]) -> Res<Vec<u8>> {
    let mut nonce = [0; 24];
    getrandom::fill(&mut nonce).map_err(|e| Fault::new("io", e.to_string()))?;
    sealed::seal(key, &nonce, kind, sha.as_bytes(), seq as u64, plain)
        .ok_or_else(|| Fault::new("io", "sync: could not seal a file"))
}

/// Where the bytes of an upload come from.
pub enum Source {
    File(PathBuf),
    Data(Vec<u8>),
}

impl Source {
    fn reader(&self) -> Res<Box<dyn Read + '_>> {
        Ok(match self {
            Source::File(p) => Box::new(File::open(p).map_err(Fault::io)?),
            Source::Data(d) => Box::new(&d[..]),
        })
    }

    fn hash(&self) -> Res<(String, i64)> {
        let mut r = self.reader()?;
        let mut h = Sha256::new();
        let mut buf = vec![0; 1 << 20];
        let mut total = 0;
        loop {
            let n = fill(&mut r, &mut buf)?;
            h.update(&buf[..n]);
            total += n as i64;
            if n < buf.len() {
                return Ok((hex(h.finalize()), total));
            }
        }
    }
}

/// Reads until buf is full or there is no more.
fn fill(r: &mut impl Read, buf: &mut [u8]) -> Res<usize> {
    let mut n = 0;
    while n < buf.len() {
        match r.read(&mut buf[n..]) {
            Ok(0) => break,
            Ok(got) => n += got,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(Fault::io(e)),
        }
    }
    Ok(n)
}

/// Whether a whole blob (its manifest) is in the synced copy.
async fn exists(host: &Host, sha: &str) -> Res<bool> {
    Ok(host.read(manifest_name(sha)).await?.is_some())
}

/// Writes one chunk. A chunk left by an earlier, unfinished upload is kept if it is right and
/// replaced if it is not.
async fn put_chunk(
    host: &Host,
    key: &Key,
    sha: &str,
    i: usize,
    plain: &[u8],
    want: &str,
) -> Res<()> {
    let name = chunk_name(sha, i);
    if let Some(old) = host.read(name.clone()).await? {
        if sealed::open(key, &old, KIND_BLOB, sha.as_bytes(), i as u64)
            .is_ok_and(|p| sum(&p) == want)
        {
            return Ok(());
        }
        host.remove(name.clone()).await?;
    }
    let data = seal(key, KIND_BLOB, sha, i, plain)?;
    host.create(name, data).await
}

/// Uploads a blob unless the synced copy already has it. The bytes must hash to sha. Says whether
/// anything was written.
pub async fn put(host: Host, key: Key, sha: String, source: Source, chunk: usize) -> Res<bool> {
    if exists(&host, &sha).await? {
        return Ok(false);
    }
    let (got, size) = source.hash()?;
    if got != sha {
        return Err(changed());
    }
    let mut manifest = Manifest {
        format: FORMAT,
        sha256: sha.clone(),
        size,
        chunk_size: chunk as i64,
        chunks: None,
    };
    {
        let mut r = source.reader()?;
        let mut buf = vec![0; chunk];
        let mut i = 0;
        loop {
            let n = fill(&mut r, &mut buf)?;
            if n == 0 {
                break;
            }
            let want = sum(&buf[..n]);
            put_chunk(&host, &key, &sha, i, &buf[..n], &want).await?;
            manifest.chunks.get_or_insert_default().push(want);
            host.advance(n).await;
            if n < chunk {
                break;
            }
            i += 1;
        }
    }
    if !manifest.valid(&sha) {
        return Err(changed());
    }
    let raw = serde_json::to_vec(&manifest).map_err(|e| Fault::new("io", e.to_string()))?;
    let data = seal(&key, KIND_MANIFEST, &sha, 0, &raw)?;
    // The manifest goes last: until it is there the blob does not exist.
    host.create(manifest_name(&sha), data).await?;
    Ok(true)
}

async fn manifest(host: &Host, key: &Key, sha: &str) -> Res<Manifest> {
    let what = format!("blob {}", short(sha));
    let Some(raw) = host.read(manifest_name(sha)).await? else {
        return Err(Fault::new("missing", what));
    };
    let plain = sealed::open(key, &raw, KIND_MANIFEST, sha.as_bytes(), 0)
        .map_err(|r| Fault::new("refused", format!("{} {what}", r as u32)))?;
    serde_json::from_slice::<Manifest>(&plain)
        .ok()
        .filter(|m| m.valid(sha))
        .ok_or_else(|| Fault::new("corrupt", what))
}

/// Reads and checks every chunk of a blob into w.
async fn read_chunks(host: &Host, key: &Key, m: &Manifest, w: &mut impl Write) -> Res<()> {
    let sha = &m.sha256;
    let mut h = Sha256::new();
    let mut total = 0;
    for (i, want) in m.chunks().iter().enumerate() {
        let what = format!("blob {}, part {}", short(sha), i + 1);
        let Some(data) = host.read(chunk_name(sha, i)).await? else {
            return Err(Fault::new("missing", what));
        };
        let plain = sealed::open(key, &data, KIND_BLOB, sha.as_bytes(), i as u64)
            .ok()
            .filter(|p| p.len() as i64 <= m.chunk_size && sum(p) == *want)
            .ok_or_else(|| Fault::new("corrupt", what))?;
        w.write_all(&plain).map_err(Fault::io)?;
        h.update(&plain);
        total += plain.len() as i64;
        host.advance(plain.len()).await;
    }
    if total != m.size || hex(h.finalize()) != *sha {
        return Err(Fault::new("corrupt", format!("blob {}", short(sha))));
    }
    Ok(())
}

/// A file that is deleted unless it is kept, also when the work is dropped halfway.
struct Temp(Option<PathBuf>);

impl Drop for Temp {
    fn drop(&mut self) {
        if let Some(p) = self.0.take() {
            let _ = std::fs::remove_file(p);
        }
    }
}

fn temp_file(dir: &Path) -> Res<(File, Temp)> {
    let mut name = [0; 8];
    getrandom::fill(&mut name).map_err(|e| Fault::new("io", e.to_string()))?;
    let path = dir.join(format!(".glossa-download-{}", hex(name)));
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let file = options.open(&path).map_err(Fault::io)?;
    Ok((file, Temp(Some(path))))
}

/// Downloads a blob into a temporary file in dir and returns its path. The file has been checked
/// against the manifest chunk by chunk and against the blob's name as a whole; if anything is wrong
/// nothing is left behind. The caller moves it into place.
pub async fn get(host: Host, key: Key, sha: String, dir: PathBuf) -> Res<PathBuf> {
    let m = manifest(&host, &key, &sha).await?;
    std::fs::create_dir_all(&dir).map_err(Fault::io)?;
    let (mut file, mut temp) = temp_file(&dir)?;
    read_chunks(&host, &key, &m, &mut file).await?;
    file.sync_all().map_err(Fault::io)?;
    drop(file);
    temp.0.take().ok_or_else(|| Fault::new("io", "no file"))
}

/// Downloads a blob of at most limit bytes into memory (a picture), checked as get checks a file.
pub async fn get_data(host: Host, key: Key, sha: String, limit: i64) -> Res<Vec<u8>> {
    let m = manifest(&host, &key, &sha).await?;
    if m.size > limit {
        return Err(Fault::new("corrupt", format!("blob {}", short(&sha))));
    }
    let mut out = Vec::new();
    read_chunks(&host, &key, &m, &mut out).await?;
    Ok(out)
}

/// Reads the whole of a stored blob back and checks it, writing nothing.
pub async fn verify(host: Host, key: Key, sha: String) -> Res<()> {
    let m = manifest(&host, &key, &sha).await?;
    read_chunks(&host, &key, &m, &mut std::io::sink()).await
}

/// Deletes a blob: the manifest first, so it stops existing at once, then its chunks.
pub async fn remove(host: Host, sha: String) -> Res<()> {
    host.remove(manifest_name(&sha)).await?;
    let prefix = format!("{sha}.");
    for (name, _) in host.files("blobs").await? {
        if name.starts_with(&prefix) {
            host.remove(format!("blobs/{name}")).await?;
        }
    }
    Ok(())
}

/// The whole blobs in the synced copy, with the size of their chunks.
pub async fn list(host: Host) -> Res<BTreeMap<String, i64>> {
    let mut out = BTreeMap::new();
    let mut sizes = BTreeMap::new();
    for (name, size) in host.files("blobs").await? {
        if let Some(sha) = name.strip_suffix(".m").filter(|s| is_sha(s)) {
            out.insert(sha.to_string(), 0);
        } else if name.len() > 64
            && let Some(sha) = name.get(..64).filter(|s| is_sha(s))
        {
            *sizes.entry(sha.to_string()).or_insert(0) += size;
        }
    }
    for (sha, size) in &mut out {
        *size = sizes.get(sha).copied().unwrap_or(0);
    }
    Ok(out)
}
