//! Small pictures of book covers, cached in the data folder (library.cover).

use super::strings;
use crate::commands::tx::{Tx, string, text};
use crate::commands::{Res, params};
use crate::reader::{zip_bytes, zip_entry};
use crate::store::base64;
use crate::xmltree::{self, Element};
use image::codecs::jpeg::JpegEncoder;
use image::imageops::{FilterType, overlay, resize};
use image::{ImageReader, Limits, Rgba, RgbaImage};
use percent_encoding::percent_decode_str;
use serde::Deserialize;
use serde_json::{Value as Json, json};
use std::collections::{HashMap, HashSet};
use std::io::Cursor;
use std::path::{Path, PathBuf};

const DEFAULT_HEIGHT: i64 = 300;
const MAX_FILE: u64 = 20 << 20;
const MAX_PIXELS: u64 = 40_000_000;

#[derive(Deserialize)]
struct Params {
    item_id: String,
    #[serde(default)]
    size: i64,
    /// Where thumbnails are kept.
    dir: PathBuf,
    /// Folder ID to where the folder is now.
    folders: HashMap<String, PathBuf>,
}

fn data_url(jpeg: &[u8]) -> Json {
    json!({"data_url": format!("data:image/jpeg;base64,{}", base64(jpeg))})
}

fn none() -> Json {
    json!({"none": true})
}

fn cover(tx: &mut Tx, p: Params) -> Res {
    let height = match p.size {
        s if s <= 0 => DEFAULT_HEIGHT,
        s => s.min(1000),
    };
    let sql = "SELECT folder_id, rel_path, format, COALESCE(sha256, '') AS sha
		FROM files WHERE item_id = ? AND deleted_at IS NULL ORDER BY rel_path";
    for r in tx.query(sql, &[text(&p.item_id)])? {
        let Some(folder) = p.folders.get(&string(&r, "folder_id")) else {
            continue;
        };
        let mut file = folder.clone();
        file.extend(string(&r, "rel_path").split('/'));
        let (format, sha) = (string(&r, "format"), string(&r, "sha"));
        return Ok(cached(&p.dir, &p.item_id, &file, &format, &sha, height));
    }
    Ok(none())
}

/// Answers from the cache when it can, else reads the cover from the file and caches it.
fn cached(dir: &Path, item: &str, file: &Path, format: &str, sha: &str, height: i64) -> Json {
    let sha = match sha.get(..12).unwrap_or(sha) {
        "" => "nosha",
        s => s,
    };
    let mut base = format!("{item}-{sha}");
    if height != DEFAULT_HEIGHT {
        base += &format!("-h{height}");
    }
    let (jpg, absent) = (
        dir.join(format!("{base}.jpg")),
        dir.join(format!("{base}.none")),
    );
    if let Ok(bytes) = std::fs::read(&jpg) {
        return data_url(&bytes);
    }
    if absent.exists() {
        return none();
    }
    let thumb = source(file, format).and_then(|src| thumbnail(&src, height as u32));
    // The cache only saves time: a picture that cannot be kept is still given.
    if std::fs::create_dir_all(dir).is_ok() {
        drop_old(dir, item, sha);
        let _ = match &thumb {
            Some(bytes) => std::fs::write(jpg, bytes),
            None => std::fs::write(absent, []),
        };
    }
    thumb.map_or_else(none, |bytes| data_url(&bytes))
}

fn names(dir: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .filter_map(|e| e.ok()?.file_name().into_string().ok())
        .collect()
}

/// Removes thumbnails of the book made from an earlier version of its file.
fn drop_old(dir: &Path, item: &str, sha: &str) {
    let (of_item, current) = (format!("{item}-"), format!("{item}-{sha}"));
    for name in names(dir) {
        if name.starts_with(&of_item) && !name.starts_with(&current) {
            let _ = std::fs::remove_file(dir.join(name));
        }
    }
}

#[derive(Deserialize)]
struct OneFile {
    item_id: String,
    file: PathBuf,
    format: String,
    sha: String,
    height: i64,
    dir: PathBuf,
}

#[derive(Deserialize)]
struct Prune {
    dir: PathBuf,
}

/// Removes thumbnails whose book is gone.
fn prune(tx: &mut Tx, p: Prune) -> Res {
    let names = names(&p.dir);
    if names.is_empty() {
        return Ok(Json::Null);
    }
    let sql = "SELECT id FROM items WHERE deleted_at IS NULL";
    let live: HashSet<String> = strings(tx, sql, "id", &[])?.into_iter().collect();
    for name in names {
        // A thumbnail's name starts with its book's id and a hyphen.
        if !name
            .match_indices('-')
            .any(|(i, _)| live.contains(&name[..i]))
        {
            let _ = std::fs::remove_file(p.dir.join(name));
        }
    }
    Ok(Json::Null)
}

/// The cover picture of a book file, as the file holds it.
fn source(file: &Path, format: &str) -> Option<Vec<u8>> {
    let beside = file.parent()?;
    for name in ["cover.jpg", "cover.jpeg", "cover.png"] {
        let path = beside.join(name);
        if std::fs::metadata(&path).is_ok_and(|m| !m.is_dir() && m.len() <= MAX_FILE) {
            if let Ok(bytes) = std::fs::read(path) {
                return Some(bytes);
            }
        }
    }
    let path = file.to_str()?;
    match format {
        "epub" => epub_cover(path),
        "docx" => ["jpeg", "jpg", "png"]
            .iter()
            .find_map(|ext| zip_bytes(path, &format!("docProps/thumbnail.{ext}"), MAX_FILE)),
        _ => None,
    }
}

/// `to` as seen from the folder of `from`, with "." and ".." taken out.
fn beside(from: &str, to: &str) -> String {
    let dir = from.rsplit_once('/').map_or("", |(dir, _)| dir);
    let mut parts: Vec<&str> = Vec::new();
    for part in dir.split('/').chain(to.split('/')) {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            part => parts.push(part),
        }
    }
    parts.join("/")
}

fn epub_cover(path: &str) -> Option<Vec<u8>> {
    let container = xmltree::parse(&zip_entry(path, "META-INF/container.xml").ok()?).ok()?;
    let mut roots = container
        .named("rootfiles")
        .flat_map(|r| r.named("rootfile"));
    let package = beside("", roots.next()?.attr("full-path"));
    let opf = xmltree::parse(&zip_entry(path, &package).ok()?).ok()?;
    let href = cover_href(&opf)?;
    zip_bytes(path, &beside(&package, &href), MAX_FILE)
}

/// The cover image's path in a package document: an EPUB 3 cover-image item, else the item an
/// EPUB 2 cover meta names, else an image whose id or path says cover.
fn cover_href(opf: &Element) -> Option<String> {
    let items: Vec<&Element> = opf
        .named("manifest")
        .flat_map(|m| m.named("item"))
        .collect();
    let image = |e: &&&Element| e.attr("media-type").starts_with("image/");
    let declared = items
        .iter()
        .filter(image)
        .find(|e| e.attr("properties").split(' ').any(|p| p == "cover-image"));
    let named = || {
        opf.named("metadata")
            .flat_map(|m| m.named("meta"))
            .filter(|m| m.attr("name") == "cover")
            .find_map(|m| {
                let wanted = m.attr("content");
                items.iter().filter(image).find(|e| e.attr("id") == wanted)
            })
    };
    let guessed = || {
        items.iter().filter(image).find(|e| {
            ["id", "href"]
                .iter()
                .any(|a| e.attr(a).to_lowercase().contains("cover"))
        })
    };
    let href = declared.or_else(named).or_else(guessed)?.attr("href");
    let href = percent_decode_str(href).decode_utf8_lossy().into_owned();
    (!href.is_empty()).then_some(href)
}

/// A picture scaled to the height, on white, as a JPEG; a smaller one keeps its size.
fn thumbnail(src: &[u8], height: u32) -> Option<Vec<u8>> {
    let reader = || {
        ImageReader::new(Cursor::new(src))
            .with_guessed_format()
            .ok()
    };
    let (w, h) = reader()?.into_dimensions().ok()?;
    if w == 0 || h == 0 || u64::from(w) * u64::from(h) > MAX_PIXELS {
        return None;
    }
    let mut decoder = reader()?;
    decoder.limits(Limits::default());
    let picture = decoder.decode().ok()?.into_rgba8();
    let (tw, th) = if h <= height {
        (w, h)
    } else {
        let tw = u64::from(w) * u64::from(height) / u64::from(h);
        ((tw as u32).max(1), height)
    };
    let scaled = if (tw, th) == (w, h) {
        picture
    } else {
        resize(&picture, tw, th, FilterType::CatmullRom)
    };
    let mut page = RgbaImage::from_pixel(tw, th, Rgba([255, 255, 255, 255]));
    overlay(&mut page, &scaled, 0, 0);
    let rgb = image::DynamicImage::ImageRgba8(page).into_rgb8();
    let mut out = Vec::new();
    rgb.write_with_encoder(JpegEncoder::new_with_quality(&mut out, 80))
        .ok()?;
    Some(out)
}

pub fn run(tx: &mut Tx, name: &str, p: Json) -> Res {
    match name {
        "library.cover_of" => cover(tx, params(p)?),
        // The cover of one file, whatever the library says about it.
        "library.cover_file" => {
            let p: OneFile = params(p)?;
            Ok(cached(
                &p.dir, &p.item_id, &p.file, &p.format, &p.sha, p.height,
            ))
        }
        "library.prune_covers" => prune(tx, params(p)?),
        _ => Err(format!("core: no command {name}").into()),
    }
}
