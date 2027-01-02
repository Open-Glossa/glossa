//! The files of CrossWire SWORD modules, as internal/bible/sword: verse-keyed texts and
//! commentaries, headword-keyed dictionaries, and the numberings' english tables. Written from
//! CrossWire's published documentation and public-domain modules (ADR 0007).
mod conf;
pub use conf::{Conf, parse as parse_conf, plain_rtf, supported};
mod dict;
mod english;
mod text;
mod v11n;

pub use dict::{Module as DictModule, walk as walk_dict};
pub use english::english_map;
pub use text::{Module, check, walk};

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};

/// Caps a decompressed block, so a damaged index cannot ask for gigabytes.
const MAX_BLOCK: u64 = 256 << 20;

fn le32(b: &[u8]) -> u32 {
    u32::from_le_bytes([b[0], b[1], b[2], b[3]])
}

fn le16(b: &[u8]) -> u16 {
    u16::from_le_bytes([b[0], b[1]])
}

fn open(path: &std::path::Path) -> Result<File, String> {
    File::open(path).map_err(|e| format!("open {}: {e}", path.display()))
}

fn load(path: &std::path::Path) -> Result<Vec<u8>, String> {
    std::fs::read(path).map_err(|e| format!("open {}: {e}", path.display()))
}

fn read_at(f: &mut File, off: u64, n: usize) -> Result<Vec<u8>, String> {
    let mut buf = vec![0; n];
    f.seek(SeekFrom::Start(off))
        .and_then(|_| f.read_exact(&mut buf))
        .map_err(|e| e.to_string())?;
    Ok(buf)
}

/// Decompresses block number n (zlib, or bzip2).
fn inflate(comp: &[u8], bzip2: bool, n: usize) -> Result<Vec<u8>, String> {
    let r: Box<dyn Read + '_> = if bzip2 {
        Box::new(bzip2::read::MultiBzDecoder::new(comp))
    } else {
        Box::new(flate2::read::ZlibDecoder::new(comp))
    };
    let mut data = vec![];
    r.take(MAX_BLOCK + 1)
        .read_to_end(&mut data)
        .map_err(|e| format!("block {n}: {e}"))?;
    if data.len() as u64 > MAX_BLOCK {
        return Err(format!("block {n} expands too far"));
    }
    Ok(data)
}

/// Windows-1252's characters for bytes 0x80-0x9F.
const CP1252: [char; 32] = [
    '€', '\u{fffd}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{fffd}', 'Ž',
    '\u{fffd}', '\u{fffd}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{fffd}',
    'ž', 'Ÿ',
];

/// An entry's text: Latin-1 modules are really Windows-1252; in UTF-8 ones each run of bad bytes
/// becomes one U+FFFD.
fn decode(raw: &[u8], latin: bool) -> String {
    if latin {
        return raw
            .iter()
            .map(|&b| match b {
                0x80..=0x9f => CP1252[(b - 0x80) as usize],
                _ => b as char,
            })
            .collect();
    }
    let mut out = String::with_capacity(raw.len());
    let mut bad = false;
    for chunk in raw.utf8_chunks() {
        if !chunk.valid().is_empty() {
            out.push_str(chunk.valid());
            bad = false;
        }
        if !chunk.invalid().is_empty() && !bad {
            out.push('\u{fffd}');
            bad = true;
        }
    }
    out
}
