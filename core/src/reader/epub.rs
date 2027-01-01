//! EPUB 3.3: META-INF/container.xml names the package document. Its manifest lists the resources,
//! its spine gives the reading order, and the navigation document (EPUB 3, the manifest item with
//! the "nav" property) or the NCX (EPUB 2, named by the spine's toc attribute) holds the table of
//! contents.

use super::sanitize::{
    IMAGE_TYPES, Image, MAX_IMAGE, Resources, book_id, data_image, has_scheme, sanitize,
};
use super::tokens::{Piece, attr, pieces};
use roxmltree::Node;
use serde::Serialize;
use std::collections::HashMap;
use std::io::Read;

/// The largest zip entry read, in bytes.
pub const MAX_ENTRY: u64 = 64 << 20;

#[derive(Serialize)]
pub struct SpineItem {
    pub idref: String,
    pub href: String,
    pub path: String,
    pub html: bool,
    /// The path of the chapter's narration timings (SMIL), if it is narrated.
    pub overlay: String,
}

#[derive(Serialize)]
pub struct TocEntry {
    pub title: String,
    pub section: usize,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub anchor: String,
    pub level: usize,
}

pub struct Epub {
    zip: zip::ZipArchive<std::io::BufReader<std::fs::File>>,
    /// The zip's names by their lowercase form.
    names: HashMap<String, String>,
    pub spine: Vec<SpineItem>,
    nav: String,
    ncx: String,
    /// The media type of each recording in the manifest, by lowercase path.
    pub audio: HashMap<String, String>,
}

/// An href relative to the document at base, as a path inside the zip, without its fragment.
pub fn resolve(base: &str, href: &str) -> String {
    let href = href.split('#').next().unwrap_or("");
    let decoded = percent_encoding::percent_decode_str(href)
        .decode_utf8()
        .map_or_else(|_| href.to_string(), |s| s.into_owned());
    let dir = match decoded.starts_with('/') {
        true => "",
        false => base.rsplit_once('/').map_or("", |x| x.0),
    };
    let mut parts: Vec<&str> = Vec::new();
    for p in dir.split('/').chain(decoded.split('/')) {
        match p {
            "" | "." => {}
            ".." if parts.last().is_some_and(|l| *l != "..") => {
                parts.pop();
            }
            p => parts.push(p),
        }
    }
    parts.join("/")
}

fn document(text: &str) -> Result<roxmltree::Document<'_>, roxmltree::Error> {
    let options = roxmltree::ParsingOptions {
        allow_dtd: true,
        ..Default::default()
    };
    roxmltree::Document::parse_with_options(text.trim_start_matches('\u{feff}'), options)
}

fn named<'a, 'i>(n: Node<'a, 'i>, name: &'static str) -> impl Iterator<Item = Node<'a, 'i>> {
    n.children()
        .filter(move |c| c.is_element() && c.tag_name().name() == name)
}

/// An attribute by its local name.
fn value<'a>(n: Node<'a, '_>, name: &str) -> &'a str {
    n.attributes()
        .find(|a| a.name() == name)
        .map_or("", |a| a.value())
}

impl Epub {
    pub fn open(path: &str) -> Result<Epub, String> {
        let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
        let zip = zip::ZipArchive::new(std::io::BufReader::new(file))
            .map_err(|_| "zip: not a valid zip file".to_string())?;
        let names = zip
            .file_names()
            .map(|n| (n.to_lowercase(), n.to_string()))
            .collect();
        let mut e = Epub {
            zip,
            names,
            spine: Vec::new(),
            nav: String::new(),
            ncx: String::new(),
            audio: HashMap::new(),
        };
        e.load()?;
        Ok(e)
    }

    fn load(&mut self) -> Result<(), String> {
        let container = self.text("META-INF/container.xml")?;
        let bad = |name: &str, e: roxmltree::Error| format!("epub: {name}: {e}");
        let d = document(&container).map_err(|e| bad("META-INF/container.xml", e))?;
        let opf = named(d.root_element(), "rootfiles")
            .flat_map(|r| named(r, "rootfile"))
            .next()
            .map(|r| value(r, "full-path").to_string())
            .ok_or("epub: container.xml names no package document")?;
        let package = self.text(&opf)?;
        let d = document(&package).map_err(|e| bad(&opf, e))?;
        let mut by_id: HashMap<&str, (&str, &str, &str)> = HashMap::new();
        for item in named(d.root_element(), "manifest").flat_map(|m| named(m, "item")) {
            let (href, media) = (value(item, "href"), value(item, "media-type"));
            by_id.insert(
                value(item, "id"),
                (href, media, value(item, "media-overlay")),
            );
            if media.starts_with("audio/") {
                self.audio
                    .insert(resolve(&opf, href).to_lowercase(), media.to_string());
            }
            if value(item, "properties").split(' ').any(|p| p == "nav") {
                self.nav = resolve(&opf, href);
            }
        }
        for spine in named(d.root_element(), "spine") {
            if let Some((href, _, _)) = by_id.get(value(spine, "toc")) {
                self.ncx = resolve(&opf, href);
            }
            for reference in named(spine, "itemref") {
                let idref = value(reference, "idref");
                let (href, media, overlay) = by_id.get(idref).copied().unwrap_or_default();
                let html = !href.is_empty() && media.contains("html");
                let overlay = by_id
                    .get(overlay)
                    .filter(|_| html)
                    .map_or_else(String::new, |o| resolve(&opf, o.0));
                self.spine.push(SpineItem {
                    idref: idref.into(),
                    href: href.into(),
                    path: resolve(&opf, href),
                    html,
                    overlay,
                });
            }
        }
        Ok(())
    }

    /// The size of an entry, if the zip has it.
    pub fn size(&mut self, name: &str) -> Option<u64> {
        let found = self.names.get(&name.to_lowercase())?;
        self.zip.by_name(found).ok().map(|f| f.size())
    }

    /// Up to len bytes of an entry from offset.
    pub fn part(&mut self, name: &str, offset: u64, len: u64) -> Result<Vec<u8>, String> {
        let missing = || format!("epub: missing {name}");
        let found = self.names.get(&name.to_lowercase()).ok_or_else(missing)?;
        let mut f = self.zip.by_name(found).map_err(|e| e.to_string())?;
        std::io::copy(&mut (&mut f).take(offset), &mut std::io::sink())
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        f.take(len)
            .read_to_end(&mut out)
            .map_err(|e| e.to_string())?;
        Ok(out)
    }

    pub fn read(&mut self, name: &str) -> Result<Vec<u8>, String> {
        match self.size(name) {
            None => Err(format!("epub: missing {name}")),
            Some(n) if n > MAX_ENTRY => Err(format!("epub: {name} is too large")),
            Some(_) => self.part(name, 0, MAX_ENTRY),
        }
    }

    fn text(&mut self, name: &str) -> Result<String, String> {
        String::from_utf8(self.read(name)?).map_err(|e| format!("epub: {name}: {e}"))
    }

    /// The 1-based spine position of a zip path.
    pub fn section(&self, path: &str) -> Option<usize> {
        let wanted = path.to_lowercase();
        let i = self
            .spine
            .iter()
            .position(|s| s.path.to_lowercase() == wanted);
        i.map(|i| i + 1)
    }

    /// The canonical fragment identifier of a spine item, as search locators give it.
    pub fn cfi(&self, section: usize) -> String {
        format!(
            "epubcfi(/6/{}[{}]!)",
            2 * section,
            self.spine[section - 1].idref
        )
    }

    /// The navigation document's or NCX's entries, or else every chapter under its first heading.
    pub fn toc(&mut self) -> Vec<TocEntry> {
        let mut out = Vec::new();
        if !self.nav.is_empty() {
            let nav = self.nav.clone();
            if let Ok(b) = self.read(&nav) {
                out = self.nav_toc(&nav, &b);
            }
        }
        if out.is_empty() && !self.ncx.is_empty() {
            let ncx = self.ncx.clone();
            if let Ok(text) = self.text(&ncx) {
                if let Ok(d) = document(&text) {
                    for map in named(d.root_element(), "navMap") {
                        self.ncx_points(&ncx, map, 1, &mut out);
                    }
                }
            }
        }
        if out.is_empty() {
            out = self.chapter_toc();
        }
        out
    }

    fn entry(&self, base: &str, href: &str, title: &str, level: usize) -> Option<TocEntry> {
        let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
        if title.is_empty() || href.is_empty() || has_scheme(href) {
            return None;
        }
        let section = self.section(&resolve(base, href))?;
        let anchor = match href.split_once('#') {
            Some((_, frag)) if !frag.is_empty() => book_id(frag),
            _ => String::new(),
        };
        Some(TocEntry {
            title,
            section,
            anchor,
            level: level.max(1),
        })
    }

    /// The links in the navigation document's toc nav; the depth of nested lists is the level.
    fn nav_toc(&self, base: &str, b: &[u8]) -> Vec<TocEntry> {
        let mut out = Vec::new();
        let (mut navs, mut depth) = (0usize, 0usize);
        let mut link: Option<String> = None;
        let mut text = String::new();
        for piece in pieces(b) {
            match piece {
                Piece::Start {
                    name,
                    attrs,
                    self_closing: false,
                } => match name.as_str() {
                    "nav" => {
                        let kinds = [attr(&attrs, "epub:type"), attr(&attrs, "type")];
                        let toc = kinds.iter().any(|k| k.split(' ').any(|w| w == "toc"));
                        if navs > 0 || toc {
                            navs += 1;
                        }
                    }
                    "ol" | "ul" if navs > 0 => depth += 1,
                    "a" if navs > 0 => {
                        link = Some(attr(&attrs, "href").to_string());
                        text.clear();
                    }
                    _ => {}
                },
                Piece::End(name) => match name.as_str() {
                    "nav" if navs > 0 => {
                        navs -= 1;
                        if navs == 0 {
                            break;
                        }
                    }
                    "ol" | "ul" if navs > 0 => depth = depth.saturating_sub(1),
                    "a" => {
                        if let Some(href) = link.take() {
                            out.extend(self.entry(base, &href, &text, depth));
                        }
                    }
                    _ => {}
                },
                Piece::Text(t) if link.is_some() => text.push_str(&t),
                _ => {}
            }
        }
        out
    }

    fn ncx_points(&self, base: &str, n: Node, level: usize, out: &mut Vec<TocEntry>) {
        for point in named(n, "navPoint") {
            let label: String = named(point, "navLabel")
                .flat_map(|l| named(l, "text"))
                .filter_map(|t| t.text())
                .collect();
            let src = named(point, "content")
                .next()
                .map_or("", |c| value(c, "src"));
            out.extend(self.entry(base, src, &label, level));
            self.ncx_points(base, point, level + 1, out);
        }
    }

    fn chapter_toc(&mut self) -> Vec<TocEntry> {
        let mut out = Vec::new();
        for i in 0..self.spine.len() {
            if !self.spine[i].html {
                continue;
            }
            let mut title = format!("Section {}", i + 1);
            let path = self.spine[i].path.clone();
            if let Ok(b) = self.read(&path) {
                let mut res = Chapter {
                    epub: self,
                    base: path,
                    no_data: true,
                };
                let heading = sanitize(&b, &mut res, false).heading;
                if !heading.is_empty() {
                    title = heading;
                }
            }
            out.push(TocEntry {
                title,
                section: i + 1,
                anchor: String::new(),
                level: 1,
            });
        }
        out
    }
}

/// The images and links of one chapter.
pub struct Chapter<'a> {
    pub epub: &'a mut Epub,
    /// The chapter's path in the zip.
    pub base: String,
    /// Keep images in place but leave out their bytes (for matching text, not showing it).
    pub no_data: bool,
}

impl Resources for Chapter<'_> {
    fn image(&mut self, src: &str) -> Option<Image> {
        if src.is_empty() || has_scheme(src) {
            return data_image(src);
        }
        let path = resolve(&self.base, src);
        let extension = path.rsplit_once('.')?.1.to_lowercase();
        let media = IMAGE_TYPES.iter().find(|(e, _)| *e == extension)?.1;
        if self.epub.size(&path)? > MAX_IMAGE {
            return None;
        }
        let data = match self.no_data {
            true => Vec::new(),
            false => self.epub.read(&path).ok()?,
        };
        Some((media.to_string(), data))
    }

    fn link(&self, href: &str) -> Option<(usize, String)> {
        let (file, frag) = href.split_once('#').unwrap_or((href, ""));
        let section = match file {
            "" => self.epub.section(&self.base),
            file => self.epub.section(&resolve(&self.base, file)),
        }?;
        let anchor = match frag {
            "" => String::new(),
            frag => book_id(frag),
        };
        Some((section, anchor))
    }
}
