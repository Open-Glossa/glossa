//! Dictionary modules (lexicons, Bible dictionaries) are keyed by headword. Layouts, all
//! little-endian, as seen in public-domain CrossWire modules:
//!
//!   RawLD   <name>.idx  start u32, size u16   into <name>.dat, where an entry is "KEY\r\n" + text
//!   RawLD4              start u32, size u32
//!   zLD     <name>.idx  start u32, size u32   into <name>.dat, where an entry is "KEY\r\n" + block u32 + entry u32
//!           <name>.zdx  offset u32, size u32  compressed blocks in <name>.zdt; a block holds a count u32,
//!                                             then start u32 and size u32 per entry, then the entry texts
use super::{MAX_BLOCK, decode, inflate, le16, le32, load, open, read_at};
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::path::PathBuf;

#[derive(Deserialize)]
pub struct Module {
    dir: PathBuf,
    /// The file name prefix of the module's files.
    prefix: String,
    driver: String,
    latin: bool,
    bzip2: bool,
}

#[derive(Serialize)]
pub struct Entry {
    pub key: String,
    pub text: String,
}

struct Blocks {
    index: Vec<u8>,
    file: File,
    bzip2: bool,
    cached: Option<usize>,
    data: Vec<u8>,
}

impl Blocks {
    fn entry(&mut self, block: usize, n: usize) -> Result<&[u8], String> {
        if self.cached != Some(block) {
            let rec = self
                .index
                .chunks_exact(8)
                .nth(block)
                .ok_or_else(|| format!("block {block} is not in the block index"))?;
            let (off, size) = (le32(rec), le32(&rec[4..]));
            if u64::from(size) > MAX_BLOCK {
                return Err(format!("block {block} is too large"));
            }
            let comp = read_at(&mut self.file, u64::from(off), size as usize)?;
            self.data = inflate(&comp, self.bzip2, block)?;
            self.cached = Some(block);
        }
        let b = &self.data;
        if b.len() < 4 {
            return Err("empty block".to_string());
        }
        let count = le32(b) as usize;
        if n >= count || count.saturating_mul(8).saturating_add(4) > b.len() {
            return Err(format!("entry {n} is not in block {block}"));
        }
        let rec = &b[4 + 8 * n..];
        let (start, size) = (le32(rec) as usize, le32(&rec[4..]) as usize);
        start
            .checked_add(size)
            .and_then(|end| b.get(start..end))
            .ok_or_else(|| format!("entry {n} runs past the end of block {block}"))
    }
}

/// Every entry with its key and text, in key order.
pub fn walk(m: &Module) -> Result<Vec<Entry>, String> {
    let (compressed, size4) = match m.driver.to_lowercase().as_str() {
        "rawld" => (false, false),
        "rawld4" => (false, true),
        "zld" => (true, false),
        _ => return Err(format!("sword: {} is not a dictionary driver", m.driver)),
    };
    let file = |ext: &str| m.dir.join(format!("{}{ext}", m.prefix));
    let rs = if size4 || compressed { 8 } else { 6 };
    let idx = load(&file(".idx"))?;
    if idx.len() % rs != 0 {
        return Err(format!(
            "sword: {}.idx is not a whole number of {rs}-byte entries",
            m.prefix
        ));
    }
    let dat = load(&file(".dat"))?;
    let mut blocks = if compressed {
        Some(Blocks {
            index: load(&file(".zdx"))?,
            file: open(&file(".zdt"))?,
            bzip2: m.bzip2,
            cached: None,
            data: vec![],
        })
    } else {
        None
    };
    let mut out = vec![];
    for (n, rec) in idx.chunks_exact(rs).enumerate() {
        let start = le32(rec) as usize;
        let size = if rs == 8 {
            le32(&rec[4..]) as usize
        } else {
            le16(&rec[4..]) as usize
        };
        let entry = start
            .checked_add(size)
            .and_then(|end| dat.get(start..end))
            .ok_or_else(|| {
                format!(
                    "sword: {} entry {n} runs past the end of the data file",
                    m.prefix
                )
            })?;
        let Some(cut) = entry.iter().position(|&b| b == b'\n') else {
            continue;
        };
        let key = decode(&entry[..cut], m.latin).trim().to_string();
        let mut body = &entry[cut + 1..];
        if let Some(blocks) = &mut blocks {
            if body.len() < 8 {
                continue;
            }
            body = blocks
                .entry(le32(body) as usize, le32(&body[4..]) as usize)
                .map_err(|e| format!("sword: {} {key:?}: {e}", m.prefix))?;
        }
        let end = body.iter().rposition(|&b| b != 0).map_or(0, |i| i + 1);
        let text = decode(&body[..end], m.latin).trim().to_string();
        if !key.is_empty() && !text.is_empty() {
            out.push(Entry { key, text });
        }
    }
    Ok(out)
}
