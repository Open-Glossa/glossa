//! Source files to verses, as importFile and detect in internal/bible/library.go.
use super::builder::{Builder, Doc};
use super::{osis, usfm, usx};
use std::path::Path;

pub fn files(paths: &[String], format: &str) -> Result<Doc, String> {
    let mut b = Builder::default();
    let (mut name, mut language) = (String::new(), String::new());
    for p in paths {
        let (n, l) = file(Path::new(p), format, &mut b)?;
        if name.is_empty() {
            name = n;
        }
        if language.is_empty() {
            language = l;
        }
    }
    Ok(Doc {
        name,
        language,
        ..b.doc()
    })
}

fn file(path: &Path, format: &str, b: &mut Builder) -> Result<(String, String), String> {
    let data = std::fs::read(path).map_err(|e| format!("open {}: {e}", path.display()))?;
    let data = data.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&data);
    let format = if format.is_empty() {
        detect(path, data)
    } else {
        format
    };
    match format {
        "osis" => return osis::read(data, b),
        "usx" => usx::read(data, b)?,
        "usfm" => usfm::read(&String::from_utf8_lossy(data), b),
        _ => {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            return Err(format!("bible: cannot tell the format of {name}"));
        }
    }
    Ok(Default::default())
}

/// A file's format from its extension and, for XML, its root element.
fn detect(path: &Path, data: &[u8]) -> &'static str {
    let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase());
    match ext.as_deref() {
        Some("usfm" | "sfm" | "ptx") => "usfm",
        Some("usx") => "usx",
        Some("osis") => "osis",
        Some("xml") => {
            let head = &data[..data.len().min(2048)];
            if head.windows(4).any(|w| w == b"<usx") {
                "usx"
            } else {
                "osis"
            }
        }
        _ => "",
    }
}
