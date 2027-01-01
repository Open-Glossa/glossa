//! What a picture file is, from its first bytes and never from its name, and its size in pixels. A
//! PNG, JPEG or GIF has to have a header that Go's image.DecodeConfig (BSD-3-Clause, Copyright The
//! Go Authors) would read, because a picture one device accepts the others must accept too.

#[derive(Clone, Copy)]
pub struct Type {
    pub mime: &'static str,
    pub ext: &'static str,
}

pub const PNG: Type = Type {
    mime: "image/png",
    ext: "png",
};
pub const JPEG: Type = Type {
    mime: "image/jpeg",
    ext: "jpg",
};
pub const GIF: Type = Type {
    mime: "image/gif",
    ext: "gif",
};
pub const WEBP: Type = Type {
    mime: "image/webp",
    ext: "webp",
};
pub const SVG: Type = Type {
    mime: "image/svg+xml",
    ext: "svg",
};

/// The file extension for a MIME type, or "" for one that is not accepted.
pub fn ext_for(mime: &str) -> &'static str {
    [PNG, JPEG, GIF, WEBP, SVG]
        .iter()
        .find(|t| t.mime == mime)
        .map_or("", |t| t.ext)
}

/// The type and size, or None for a file that is not a picture that can be kept. An SVG is only
/// recognised here (svg::sanitise reads it properly).
pub fn sniff(data: &[u8]) -> Option<(Type, i64, i64)> {
    let (t, size) = if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        (PNG, png(data))
    } else if data.starts_with(b"\xff\xd8\xff") {
        (JPEG, jpeg(data))
    } else if data.starts_with(b"GIF87a") || data.starts_with(b"GIF89a") {
        (GIF, gif(data))
    } else if data.len() >= 12 && &data[..4] == b"RIFF" && &data[8..12] == b"WEBP" {
        (WEBP, webp(data))
    } else if looks_like_svg(data) {
        return Some((SVG, 0, 0));
    } else {
        return None;
    };
    let (w, h) = size?;
    (w > 0 && h > 0).then_some((t, w, h))
}

fn looks_like_svg(data: &[u8]) -> bool {
    let head = &data[..data.len().min(4096)];
    let head = head.strip_prefix(b"\xef\xbb\xbf").unwrap_or(head);
    head.windows(4).any(|w| w.eq_ignore_ascii_case(b"<svg"))
}

fn le16(d: &[u8]) -> i64 {
    i64::from(u16::from_le_bytes([d[0], d[1]]))
}

/// The size from a WebP file's first chunk: lossy (VP8), lossless (VP8L) or extended (VP8X).
fn webp(d: &[u8]) -> Option<(i64, i64)> {
    if d.len() < 30 {
        return None;
    }
    let le24 = |at: usize| i64::from(u32::from_le_bytes([d[at], d[at + 1], d[at + 2], 0]));
    Some(match &d[12..16] {
        b"VP8 " if d[23..26] == [0x9d, 0x01, 0x2a] => {
            (le16(&d[26..]) & 0x3fff, le16(&d[28..]) & 0x3fff)
        }
        b"VP8L" if d[20] == 0x2f => {
            let bits = u32::from_le_bytes([d[21], d[22], d[23], d[24]]);
            (
                i64::from(bits & 0x3fff) + 1,
                i64::from((bits >> 14) & 0x3fff) + 1,
            )
        }
        b"VP8X" => (le24(24) + 1, le24(27) + 1),
        _ => return None,
    })
}

fn gif(d: &[u8]) -> Option<(i64, i64)> {
    let head = d.get(..13)?;
    let flags = head[10];
    if flags & 0x80 != 0 {
        d.get(13..13 + (3 << (1 + (flags & 7))))?; // the global colour table
    }
    Some((le16(&head[6..]), le16(&head[8..])))
}

/// Reads bytes in turn; None at the end of the file.
struct Bytes<'a>(&'a [u8]);

impl<'a> Bytes<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (head, rest) = self.0.split_at_checked(n)?;
        self.0 = rest;
        Some(head)
    }

    fn byte(&mut self) -> Option<u8> {
        self.take(1).map(|b| b[0])
    }

    fn be32(&mut self) -> Option<u32> {
        self.take(4)
            .map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }
}

/// A PNG chunk's data, if its checksum is right.
fn checked<'a>(b: &mut Bytes<'a>, kind: &[u8], length: usize) -> Option<&'a [u8]> {
    let data = b.take(length)?;
    let mut crc = flate2::Crc::new();
    crc.update(kind);
    crc.update(data);
    (b.be32()? == crc.sum()).then_some(data)
}

/// The header of a PNG: IHDR, and for one with a palette the palette after it.
fn png(d: &[u8]) -> Option<(i64, i64)> {
    let mut b = Bytes(&d[8..]);
    // 0 before IHDR, 1 after it, 2 after PLTE.
    let mut stage = 0;
    let (mut size, mut depth, mut colour, mut palette) = ((0, 0), 0u8, 0u8, 0usize);
    loop {
        let length = b.be32()?;
        let kind = b.take(4)?;
        match kind {
            b"IHDR" => {
                if stage != 0 || length != 13 {
                    return None;
                }
                let h = checked(&mut b, kind, 13)?;
                let w = i32::from_be_bytes([h[0], h[1], h[2], h[3]]);
                let ht = i32::from_be_bytes([h[4], h[5], h[6], h[7]]);
                (depth, colour) = (h[8], h[9]);
                let known = matches!(
                    (depth, colour),
                    (1 | 2 | 4, 0 | 3) | (8, 0 | 2 | 3 | 4 | 6) | (16, 0 | 2 | 4 | 6)
                );
                // Compression and filter methods, and interlacing.
                if h[10] != 0 || h[11] != 0 || h[12] > 1 || w <= 0 || ht <= 0 || !known {
                    return None;
                }
                size = (i64::from(w), i64::from(ht));
                stage = 1;
                if colour != 3 {
                    return Some(size);
                }
            }
            b"PLTE" => {
                let n = length as usize / 3;
                if stage != 1 || length % 3 != 0 || n == 0 || n > 256 || n > 1 << depth.min(16) {
                    return None;
                }
                if !matches!(colour, 2 | 3 | 6) {
                    return None;
                }
                checked(&mut b, kind, n * 3)?;
                palette = n;
                stage = 2;
            }
            b"tRNS" => {
                // Only a paletted PNG gets past IHDR, and its palette comes first.
                if stage != 2 || length as usize > 256 || length as usize > palette {
                    return None;
                }
                checked(&mut b, kind, length as usize)?;
                return Some(size);
            }
            // The palette has to come before the pixels.
            b"IDAT" => return (stage == 2).then_some(size),
            b"IEND" => return None,
            _ => {
                if length > 0x7fff_ffff {
                    return None;
                }
                checked(&mut b, kind, length as usize)?;
            }
        }
    }
}

/// The markers of a JPEG up to its size: the frame header, or for a file without a JFIF marker the
/// first scan.
fn jpeg(d: &[u8]) -> Option<(i64, i64)> {
    let mut b = Bytes(&d[2..]);
    let mut frame = None;
    let mut jfif = false;
    loop {
        let (mut first, mut second) = (b.byte()?, b.byte()?);
        while first != 0xff {
            // Stray bytes between markers are passed over.
            (first, second) = (second, b.byte()?);
        }
        let mut marker = second;
        if marker == 0 {
            continue;
        }
        while marker == 0xff {
            marker = b.byte()?; // fill bytes
        }
        if marker == 0xd9 {
            return None; // the end, with no picture in it
        }
        if (0xd0..=0xd7).contains(&marker) {
            continue;
        }
        let length = b.take(2)?;
        let n = usize::from(u16::from_be_bytes([length[0], length[1]])).checked_sub(2)?;
        match marker {
            0xc0..=0xc2 => {
                if frame.is_some() {
                    return None;
                }
                frame = Some(frame_size(&mut b, n)?);
                if jfif {
                    return frame;
                }
            }
            0xda => return frame,
            0xe0 => {
                let data = b.take(n)?;
                if n >= 5 {
                    jfif = data.starts_with(b"JFIF\0");
                }
            }
            0xc4 | 0xdb | 0xdd | 0xe1..=0xef | 0xfe => {
                b.take(n)?;
            }
            _ => return None,
        }
    }
}

/// The size a start-of-frame segment gives, if the frame is of a kind that can be decoded.
fn frame_size(b: &mut Bytes, n: usize) -> Option<(i64, i64)> {
    let parts = match n {
        9 => 1,
        15 => 3,
        18 => 4,
        _ => return None,
    };
    let s = b.take(n)?;
    if s[0] != 8 || usize::from(s[5]) != parts {
        return None;
    }
    let height = i64::from(u16::from_be_bytes([s[1], s[2]]));
    let width = i64::from(u16::from_be_bytes([s[3], s[4]]));
    let mut sampling = [(0, 0); 4];
    for i in 0..parts {
        let (id, hv, table) = (s[6 + 3 * i], s[7 + 3 * i], s[8 + 3 * i]);
        let (h, v) = (hv >> 4, hv & 0x0f);
        if (0..i).any(|j| s[6 + 3 * j] == id)
            || table > 3
            || !(1..=4).contains(&h)
            || !(1..=4).contains(&v)
            || h == 3
            || v == 3
        {
            return None;
        }
        if parts == 4 {
            let fits = match i {
                0 => hv == 0x11 || hv == 0x22,
                3 => sampling[0] == (h, v),
                _ => hv == 0x11,
            };
            if !fits {
                return None;
            }
        }
        sampling[i] = if parts == 1 { (1, 1) } else { (h, v) };
    }
    if parts == 3 {
        let max_h = sampling[..3].iter().map(|s| s.0).max().unwrap_or(1);
        let max_v = sampling[..3].iter().map(|s| s.1).max().unwrap_or(1);
        if sampling[..3]
            .iter()
            .any(|&(h, v)| max_h % h != 0 || max_v % v != 0)
        {
            return None;
        }
    }
    Some((width, height))
}
