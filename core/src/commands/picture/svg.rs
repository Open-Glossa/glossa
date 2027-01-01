//! An SVG is a program as much as a picture: it can hold scripts, event handlers, links to other
//! sites and references to other files. It is never kept as it came. It is read as XML and written
//! again from an allow-list: only the drawing elements and presentation attributes below survive,
//! and anything that could run code or reach outside the file is dropped. What is stored (and so
//! hashed and synced) is the clean copy.
//!
//! Dropped for good: script, style (a style sheet can import and fetch), foreignObject, animation
//! (set, animate ...: they can rewrite an attribute into a link), feImage, any element in another
//! namespace, every on* attribute, every attribute not listed, comments, processing instructions
//! and DOCTYPE. A link (href, xlink:href) is kept only as "#id" inside the file, or as an embedded
//! raster picture. url(...) in a value is kept only as url(#id). A "javascript:" or "data:"
//! anywhere else drops the attribute. <a> is unwrapped: its children stay, the link goes.

use super::xml::{Attr, Decoder, Token};
use regex::Regex;
use std::sync::LazyLock;

const SVG_NS: &str = "http://www.w3.org/2000/svg";
const XLINK_NS: &str = "http://www.w3.org/1999/xlink";
const XML_NS: &str = "http://www.w3.org/XML/1998/namespace";

const MAX_DEPTH: usize = 64;
const MAX_ELEMENTS: usize = 50000;

const NOT_SVG: &str = "this is not a valid SVG picture";

const ELEMENTS: &str = "svg g defs symbol use title desc path rect circle ellipse line polyline \
polygon text tspan textPath image linearGradient radialGradient stop clipPath mask pattern marker \
filter feBlend feColorMatrix feComposite feFlood feGaussianBlur feMerge feMergeNode feOffset \
feDropShadow feComponentTransfer feFuncR feFuncG feFuncB feFuncA feMorphology feTurbulence";

const ATTRIBUTES: &str = "id class d x y x1 x2 y1 y2 cx cy r rx ry fx fy width height \
points transform viewBox preserveAspectRatio version fill fill-opacity fill-rule stroke stroke-width \
stroke-opacity stroke-linecap stroke-linejoin stroke-miterlimit stroke-dasharray stroke-dashoffset \
opacity color display visibility overflow clip-path clip-rule mask filter marker-start marker-mid \
marker-end font-family font-size font-style font-weight font-variant text-anchor text-decoration \
dominant-baseline alignment-baseline baseline-shift letter-spacing word-spacing writing-mode dx dy \
rotate textLength lengthAdjust startOffset method spacing offset stop-color stop-opacity \
gradientUnits gradientTransform spreadMethod patternUnits patternContentUnits patternTransform \
clipPathUnits maskUnits maskContentUnits markerWidth markerHeight markerUnits refX refY orient \
filterUnits primitiveUnits in in2 result mode type values stdDeviation dx2 flood-color \
flood-opacity operator k1 k2 k3 k4 radius baseFrequency numOctaves seed slope intercept amplitude \
exponent tableValues style space vector-effect paint-order shape-rendering text-rendering \
image-rendering color-interpolation-filters lang mix-blend-mode isolation href xlink:href xml:space";

fn listed(list: &str, name: &str) -> bool {
    list.split(' ').any(|x| x == name)
}

fn regex(pattern: &str) -> Regex {
    Regex::new(pattern).expect("a fixed pattern")
}

// The white space of the patterns is Go's \s: ASCII only.
static URL: LazyLock<Regex> = LazyLock::new(|| regex(r"(?i)url\([\t\n\f\r ]*([^)]*)\)"));
static RASTER: LazyLock<Regex> = LazyLock::new(|| {
    regex(r"^data:image/(?:png|jpeg|gif|webp);base64,[A-Za-z0-9+/=\t\n\f\r ]+$")
});
static BAD_SCHEME: LazyLock<Regex> = LazyLock::new(|| {
    regex(r"(?i)(?:javascript|vbscript|data|file|https?|ftp)[\t\n\f\r ]*:")
});
static BAD_STYLE: LazyLock<Regex> = LazyLock::new(|| {
    regex(r"(?i)expression|behaviou?r|-moz-binding|@import|javascript|\\")
});

/// xml.EscapeText.
fn escape(out: &mut String, s: &str) {
    for c in s.chars() {
        match c {
            '"' => out.push_str("&#34;"),
            '\'' => out.push_str("&#39;"),
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '\t' => out.push_str("&#x9;"),
            '\n' => out.push_str("&#xA;"),
            '\r' => out.push_str("&#xD;"),
            '\u{fffe}' | '\u{ffff}' => out.push('\u{fffd}'),
            c if c < ' ' => out.push('\u{fffd}'),
            c => out.push(c),
        }
    }
}

/// A plain attribute value, or "" when it names a script or a place outside the file.
fn clean_value(v: &str) -> &str {
    if BAD_SCHEME.is_match(v) {
        return "";
    }
    let inside = URL.captures_iter(v).all(|m| {
        let r = m[1].trim().trim_matches(['"', '\'']);
        r.starts_with('#')
    });
    if inside { v } else { "" }
}

/// The declarations of a style attribute that are safe.
fn clean_style(s: &str) -> String {
    s.split(';')
        .map(str::trim)
        .filter(|d| d.contains(':') && !BAD_STYLE.is_match(d) && !clean_value(d).is_empty())
        .collect::<Vec<_>>()
        .join(";")
}

fn clean_attrs(attrs: &[Attr], element: &str) -> Vec<String> {
    let mut out = Vec::new();
    for a in attrs {
        let local = &a.name.local;
        let name = match a.name.space.as_str() {
            "" | SVG_NS => local.clone(),
            XLINK_NS | "xlink" => format!("xlink:{local}"),
            XML_NS => format!("xml:{local}"),
            _ => continue, // xmlns declarations and other namespaces
        };
        if name == "xmlns"
            || name.starts_with("xmlns:")
            || name.to_lowercase().starts_with("on")
            || name.contains(' ')
            || !listed(ATTRIBUTES, &name)
        {
            continue;
        }
        let v = match name.as_str() {
            "href" | "xlink:href" => {
                let v = a.value.trim();
                let local = v.starts_with('#') && !v.contains([' ', '\t', '\r', '\n']);
                if !local && !(element == "image" && RASTER.is_match(v)) {
                    continue;
                }
                v.to_string()
            }
            "style" => {
                let v = clean_style(&a.value);
                if v.is_empty() {
                    continue;
                }
                v
            }
            _ => {
                let v = clean_value(&a.value);
                if v.is_empty() && !a.value.is_empty() {
                    continue;
                }
                v.to_string()
            }
        };
        let mut attr = format!("{name}=\"");
        escape(&mut attr, &v);
        attr.push('"');
        out.push(attr);
    }
    out
}

/// A width or height without units (or in px), rounded; 0 when it says none.
fn pixels(s: &str) -> i64 {
    let s = s.trim();
    let s = s.strip_suffix("px").unwrap_or(s);
    match s.parse::<f64>() {
        Ok(f) if f > 0.0 && f < 1e6 => (f + 0.5) as i64,
        _ => 0,
    }
}

/// The picture's size: the viewBox's, else width and height.
fn size(attrs: &[Attr]) -> (i64, i64) {
    let (mut view_box, mut width, mut height) = ("", "", "");
    for a in attrs {
        match a.name.local.as_str() {
            "viewBox" => view_box = &a.value,
            "width" => width = &a.value,
            "height" => height = &a.value,
            _ => {}
        }
    }
    let view_box = view_box.replace(',', " ");
    let f: Vec<&str> = view_box.split_whitespace().collect();
    if f.len() == 4
        && let (Ok(w), Ok(h)) = (f[2].parse::<f64>(), f[3].parse::<f64>())
        && w > 0.0
        && h > 0.0
        && w < 1e6
        && h < 1e6
    {
        return ((w + 0.5) as i64, (h + 0.5) as i64);
    }
    (pixels(width), pixels(height))
}

struct Frame {
    name: String,
    /// This element is dropped with everything inside it.
    skip: bool,
    /// This element is unwrapped: only its children are kept.
    wrap: bool,
}

/// A clean copy of an SVG, and its width and height.
pub fn sanitise(data: &[u8]) -> Result<(Vec<u8>, i64, i64), &'static str> {
    let data = data.strip_prefix(b"\xef\xbb\xbf").unwrap_or(data);
    let mut dec = Decoder::new(data);
    let mut out = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    let mut stack: Vec<Frame> = Vec::new();
    let (mut w, mut h, mut elements) = (0, 0, 0);
    let mut root_seen = false;
    while let Some(token) = dec.token().map_err(|_| NOT_SVG)? {
        let skipping = stack.last().is_some_and(|f| f.skip);
        match token {
            Token::Start(name, attrs) => {
                elements += 1;
                if elements > MAX_ELEMENTS || stack.len() >= MAX_DEPTH {
                    return Err("this SVG is too complicated");
                }
                let frame = |skip, wrap| Frame {
                    name: name.local.clone(),
                    skip,
                    wrap,
                };
                if skipping {
                    stack.push(frame(true, false));
                    continue;
                }
                let ok_ns = name.space.is_empty() || name.space == SVG_NS;
                let local = name.local.as_str();
                if !root_seen && (!ok_ns || local != "svg") {
                    return Err(NOT_SVG);
                }
                if local == "a" && ok_ns {
                    stack.push(frame(false, true));
                    continue;
                }
                if !ok_ns || !listed(ELEMENTS, local) {
                    stack.push(frame(true, false));
                    continue;
                }
                let mut kept = clean_attrs(&attrs, local);
                if !root_seen {
                    root_seen = true;
                    (w, h) = size(&attrs);
                    kept.insert(0, format!("xmlns:xlink=\"{XLINK_NS}\""));
                    kept.insert(0, format!("xmlns=\"{SVG_NS}\""));
                }
                out.push('<');
                out.push_str(local);
                for a in kept {
                    out.push(' ');
                    out.push_str(&a);
                }
                out.push('>');
                stack.push(frame(false, false));
            }
            Token::End => {
                if let Some(f) = stack.pop()
                    && !f.skip
                    && !f.wrap
                {
                    out.push_str("</");
                    out.push_str(&f.name);
                    out.push('>');
                }
            }
            Token::Text(text) => {
                if let Some(f) = stack.last()
                    && !f.skip
                    && f.name != "style"
                    && f.name != "script"
                {
                    escape(&mut out, &text);
                }
            }
            Token::Other => {} // comments, DOCTYPE and processing instructions are not copied
        }
    }
    if !root_seen || !stack.is_empty() {
        return Err(NOT_SVG);
    }
    Ok((out.into_bytes(), w, h))
}
