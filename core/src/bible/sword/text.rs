//! Verse-keyed modules. Index layouts, all little-endian:
//!
//!   RawText  ot.vss / nt.vss  start u32, size u16   text in ot / nt
//!   RawText4                  start u32, size u32
//!   zText    ot.bzv / nt.bzv  block u32, start u32, size u16   (start and size within the block)
//!            The b in .bzv/.bzs/.bzz is the block size (BlockType): b book, c chapter, v verse.
//!   zText4                    block u32, start u32, size u32
//!   zText    ot.bzs / nt.bzs  offset u32, size u32, uncompressed size u32   blocks in ot.bzz / nt.bzz
use super::v11n::{self, Versification};
use super::{MAX_BLOCK, decode, inflate, le16, le32, load, open, read_at};
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::path::{Path, PathBuf};

const TESTAMENTS: [&str; 2] = ["ot", "nt"];
/// Caps one entry.
const MAX_ENTRY: usize = 16 << 20;

/// What the .conf says about a module's files.
#[derive(Deserialize)]
pub struct Module {
    dir: PathBuf,
    driver: String,
    versification: String,
    latin: bool,
    bzip2: bool,
    /// b, c or v: the block size letter in compressed file names.
    block: String,
}

#[derive(Serialize)]
pub struct Entry {
    pub id: i64,
    pub intro: bool,
    pub markup: String,
}

struct Text<'a> {
    m: &'a Module,
    v: Versification,
    compressed: bool,
    /// 2 or 4.
    size_bytes: usize,
}

impl Module {
    fn text(&self) -> Result<Text<'_>, String> {
        let driver = self.driver.to_lowercase();
        let (compressed, size_bytes) = match driver.as_str() {
            "rawtext" | "rawcom" => (false, 2),
            "rawtext4" | "rawcom4" => (false, 4),
            "ztext" | "zcom" => (true, 2),
            "ztext4" | "zcom4" => (true, 4),
            _ => return Err(format!("sword: {} modules cannot be read yet", self.driver)),
        };
        Ok(Text {
            m: self,
            v: v11n::lookup(&self.versification)?,
            compressed,
            size_bytes,
        })
    }
}

impl Text<'_> {
    fn record_size(&self) -> usize {
        self.size_bytes + if self.compressed { 8 } else { 4 }
    }

    fn index_name(&self, i: usize) -> String {
        if self.compressed {
            format!("{}.{}zv", TESTAMENTS[i], self.m.block)
        } else {
            format!("{}.vss", TESTAMENTS[i])
        }
    }

    fn file(&self, name: &str) -> PathBuf {
        Path::new(&self.m.dir).join(name)
    }

    /// Counts a testament's index entries; None when the testament is absent.
    fn entries(&self, i: usize) -> Result<Option<usize>, String> {
        let name = self.index_name(i);
        let info = match std::fs::metadata(self.file(&name)) {
            Ok(info) => info,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.to_string()),
        };
        // Some modules carry an empty testament: a one-record index and no text. That testament
        // is absent.
        let data = if self.compressed {
            format!("{}.{}zz", TESTAMENTS[i], self.m.block)
        } else {
            TESTAMENTS[i].to_string()
        };
        if std::fs::metadata(self.file(&data)).is_ok_and(|d| d.len() == 0) {
            return Ok(None);
        }
        let rs = self.record_size() as u64;
        if info.len() % rs != 0 {
            return Err(format!(
                "sword: {name} is {} bytes, not a whole number of {rs}-byte entries",
                info.len()
            ));
        }
        Ok(Some((info.len() / rs) as usize))
    }

    /// Each testament's index must have exactly the entries its numbering needs, which also
    /// confirms the numbering is right.
    fn check(&self) -> Result<(), String> {
        let mut found = false;
        for (i, testament) in TESTAMENTS.iter().enumerate() {
            let Some(n) = self.entries(i)? else { continue };
            found = true;
            let want = self.v.entries(i);
            if n != want {
                return Err(format!(
                    "sword: {testament} index has {n} entries; the {} numbering needs {want}",
                    self.v.name
                ));
            }
        }
        if !found {
            return Err("sword: the module folder has no text files".to_string());
        }
        Ok(())
    }

    fn walk_testament(&self, i: usize, out: &mut Vec<Entry>) -> Result<(), String> {
        let index = load(&self.file(&self.index_name(i)))?;
        let mut source = Source::open(self, i)?;
        let records = index.chunks_exact(self.record_size());
        for (n, (slot, rec)) in self.v.slots(i).iter().zip(records).enumerate() {
            let raw = source.entry(rec, self.size_bytes).map_err(|e| {
                format!(
                    "entry {n} ({}): {e}",
                    crate::bible::numbering::format(slot.id)
                )
            })?;
            let markup = decode(raw, self.m.latin);
            if slot.id != 0 && !markup.trim().is_empty() {
                out.push(Entry {
                    id: slot.id,
                    intro: slot.intro,
                    markup,
                });
            }
        }
        Ok(())
    }
}

/// Reads entry text for one testament.
struct Source {
    file: File,
    /// The block index of a compressed module.
    blocks: Option<Vec<u8>>,
    bzip2: bool,
    cached: Option<usize>,
    data: Vec<u8>,
}

impl Source {
    fn open(t: &Text, i: usize) -> Result<Source, String> {
        let name = TESTAMENTS[i];
        let (file, blocks) = if t.compressed {
            let b = &t.m.block;
            let blocks = load(&t.file(&format!("{name}.{b}zs")))?;
            if blocks.len() % 12 != 0 {
                return Err(format!(
                    "{name}.{b}zs is not a whole number of 12-byte entries"
                ));
            }
            (open(&t.file(&format!("{name}.{b}zz")))?, Some(blocks))
        } else {
            (open(&t.file(name))?, None)
        };
        Ok(Source {
            file,
            blocks,
            bzip2: t.m.bzip2,
            cached: None,
            data: vec![],
        })
    }

    fn entry(&mut self, rec: &[u8], size_bytes: usize) -> Result<&[u8], String> {
        let size = |b: &[u8]| {
            if size_bytes == 2 {
                le16(b) as usize
            } else {
                le32(b) as usize
            }
        };
        if self.blocks.is_none() {
            let (start, n) = (le32(rec), size(&rec[4..]));
            if n > MAX_ENTRY {
                return Err(format!("entry of {n} bytes is too large"));
            }
            self.data = read_at(&mut self.file, u64::from(start), n)?;
            return Ok(&self.data);
        }
        let (b, start, n) = (
            le32(rec) as usize,
            le32(&rec[4..]) as usize,
            size(&rec[8..]),
        );
        if n == 0 {
            return Ok(&[]);
        }
        self.load(b)?;
        start
            .checked_add(n)
            .and_then(|end| self.data.get(start..end))
            .ok_or_else(|| format!("entry runs past the end of block {b}"))
    }

    fn load(&mut self, b: usize) -> Result<(), String> {
        if self.cached == Some(b) {
            return Ok(());
        }
        let rec = self
            .blocks
            .as_deref()
            .and_then(|blocks| blocks.chunks_exact(12).nth(b))
            .ok_or_else(|| format!("block {b} is not in the block index"))?;
        let (off, n) = (le32(rec), le32(&rec[4..]));
        if u64::from(n) > MAX_BLOCK {
            return Err(format!("block {b} is too large"));
        }
        let comp = read_at(&mut self.file, u64::from(off), n as usize)
            .map_err(|e| format!("block {b}: {e}"))?;
        self.data = inflate(&comp, self.bzip2, b)?;
        self.cached = Some(b);
        Ok(())
    }
}

/// Checks a module folder and returns the OpenGlossa numbering its verse IDs are in.
pub fn check(m: &Module) -> Result<&'static str, String> {
    let t = m.text()?;
    t.check()?;
    Ok(t.v.system)
}

/// Every non-empty entry in canonical order.
pub fn walk(m: &Module) -> Result<Vec<Entry>, String> {
    let t = m.text()?;
    let mut out = vec![];
    for (i, testament) in TESTAMENTS.iter().enumerate() {
        if t.entries(i)?.is_some() {
            t.walk_testament(i, &mut out)
                .map_err(|e| format!("sword: {testament}: {e}"))?;
        }
    }
    Ok(out)
}
