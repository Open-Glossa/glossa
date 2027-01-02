//! The XML reading of Go's encoding/xml (BSD-3-Clause, Copyright The Go Authors), in its strict
//! mode. The SVG cleaner is built on it because a picture is named by the SHA-256 of its cleaned
//! bytes: reading a file any differently would give the same picture a second name.

use super::names::{FIRST, SECOND};
use std::collections::HashMap;

const XML_URL: &str = "http://www.w3.org/XML/1998/namespace";

#[derive(Clone, Default)]
pub struct Name {
    pub space: String,
    pub local: String,
}

pub struct Attr {
    pub name: Name,
    pub value: String,
}

pub enum Token {
    Start(Name, Vec<Attr>),
    End,
    Text(String),
    /// A comment, directive or processing instruction.
    Other,
}

/// The file is not well-formed.
#[derive(Debug)]
pub struct Bad;

type Read<T> = Result<T, Bad>;

enum Raw {
    Start(Name, Vec<Attr>),
    End(Name),
    Text(String),
    Other,
}

enum Level {
    Element(Name),
    /// A namespace prefix to put back when the element above it ends.
    Ns(String, Option<String>),
}

pub struct Decoder<'a> {
    data: &'a [u8],
    at: usize,
    stack: Vec<Level>,
    ns: HashMap<String, String>,
    /// The element that a <x/> still has to close.
    to_close: Option<Name>,
}

fn name_byte(c: u8) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, b'_' | b':' | b'.' | b'-')
}

fn in_table(table: &[(u32, u32, u32)], c: u32) -> bool {
    let i = table.partition_point(|&(_, last, _)| last < c);
    table
        .get(i)
        .is_some_and(|&(first, _, step)| c >= first && (c - first).is_multiple_of(step))
}

fn is_name(s: &[u8]) -> bool {
    let Ok(s) = std::str::from_utf8(s) else {
        return false;
    };
    let mut chars = s.chars();
    chars.next().is_some_and(|c| in_table(FIRST, c as u32))
        && chars.all(|c| in_table(FIRST, c as u32) || in_table(SECOND, c as u32))
}

fn in_character_range(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\r' | ' '..='\u{d7ff}' | '\u{e000}'..='\u{fffd}' | '\u{10000}'..)
}

/// The value of param="..." in an XML declaration.
fn declared<'s>(param: &str, s: &'s [u8]) -> &'s [u8] {
    let param = format!("{param}=");
    let find = |hay: &[u8]| hay.windows(param.len()).position(|w| w == param.as_bytes());
    let mut i = 0;
    let mut quote = 0;
    while i < s.len() {
        let sub = &s[i..];
        let Some(k) = find(sub) else { return b"" };
        if param.len() + k >= sub.len() {
            return b"";
        }
        i += param.len() + k + 1;
        let c = sub[param.len() + k];
        if c == b'\'' || c == b'"' {
            quote = c;
            break;
        }
    }
    if quote == 0 {
        return b"";
    }
    match s[i..].iter().position(|&c| c == quote) {
        Some(j) => &s[i..i + j],
        None => b"",
    }
}

impl<'a> Decoder<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Decoder {
            data,
            at: 0,
            stack: Vec::new(),
            ns: HashMap::new(),
            to_close: None,
        }
    }

    fn getc(&mut self) -> Option<u8> {
        let b = *self.data.get(self.at)?;
        self.at += 1;
        Some(b)
    }

    /// A byte that has to be there.
    fn must(&mut self) -> Read<u8> {
        self.getc().ok_or(Bad)
    }

    /// Puts back the byte last read.
    fn unget(&mut self) {
        self.at -= 1;
    }

    fn space(&mut self) {
        while let Some(b' ' | b'\r' | b'\n' | b'\t') = self.data.get(self.at) {
            self.at += 1;
        }
    }

    /// The bytes of a name, if one starts here. A name cannot end the file.
    fn read_name(&mut self, into: &mut Vec<u8>) -> Read<bool> {
        let b = self.must()?;
        if b < 0x80 && !name_byte(b) {
            self.unget();
            return Ok(false);
        }
        into.push(b);
        loop {
            let b = self.must()?;
            if b < 0x80 && !name_byte(b) {
                self.unget();
                return Ok(true);
            }
            into.push(b);
        }
    }

    fn name(&mut self) -> Read<String> {
        let mut b = Vec::new();
        if !self.read_name(&mut b)? || !is_name(&b) {
            return Err(Bad);
        }
        String::from_utf8(b).map_err(|_| Bad)
    }

    /// A name with its namespace prefix, as written.
    fn ns_name(&mut self) -> Read<Name> {
        let s = self.name()?;
        if s.matches(':').count() > 1 {
            return Err(Bad);
        }
        Ok(match s.split_once(':') {
            Some((space, local)) if !space.is_empty() && !local.is_empty() => Name {
                space: space.into(),
                local: local.into(),
            },
            _ => Name {
                space: String::new(),
                local: s,
            },
        })
    }

    /// Character data: up to a '<', to the closing quote, or to the end of a CDATA section.
    fn text(&mut self, quote: Option<u8>, cdata: bool) -> Read<String> {
        let (mut b0, mut b1) = (0u8, 0u8);
        let mut out = Vec::new();
        let mut trim = 0;
        loop {
            let Some(b) = self.getc() else {
                if cdata {
                    return Err(Bad);
                }
                break;
            };
            if quote.is_none() && b0 == b']' && b1 == b']' && b == b'>' {
                if cdata {
                    trim = 2;
                    break;
                }
                return Err(Bad); // ]]> outside a CDATA section
            }
            if b == b'<' && !cdata {
                if quote.is_some() {
                    return Err(Bad);
                }
                self.unget();
                break;
            }
            if quote == Some(b) {
                break;
            }
            if b == b'&' && !cdata {
                let c = self.reference()?;
                out.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes());
                (b0, b1) = (0, 0);
                continue;
            }
            if b == b'\r' {
                out.push(b'\n');
            } else if !(b1 == b'\r' && b == b'\n') {
                out.push(b);
            }
            (b0, b1) = (b1, b);
        }
        out.truncate(out.len() - trim);
        let s = String::from_utf8(out).map_err(|_| Bad)?;
        if !s.chars().all(in_character_range) {
            return Err(Bad);
        }
        Ok(s)
    }

    /// The character an entity or character reference stands for, after its '&'.
    fn reference(&mut self) -> Read<char> {
        let mut b = self.must()?;
        if b == b'#' {
            b = self.must()?;
            let mut base = 10;
            if b == b'x' {
                base = 16;
                b = self.must()?;
            }
            let mut digits = String::new();
            while b.is_ascii_digit() || base == 16 && b.is_ascii_hexdigit() {
                digits.push(b as char);
                b = self.must()?;
            }
            if b != b';' {
                return Err(Bad);
            }
            let n = u64::from_str_radix(&digits, base).map_err(|_| Bad)?;
            if n > 0x10FFFF {
                return Err(Bad);
            }
            return Ok(char::from_u32(n as u32).unwrap_or('\u{fffd}'));
        }
        self.unget();
        let mut name = Vec::new();
        self.read_name(&mut name)?;
        if self.must()? != b';' || !is_name(&name) {
            return Err(Bad);
        }
        match name.as_slice() {
            b"lt" => Ok('<'),
            b"gt" => Ok('>'),
            b"amp" => Ok('&'),
            b"apos" => Ok('\''),
            b"quot" => Ok('"'),
            _ => Err(Bad),
        }
    }

    /// Reads past what follows "<!" when it is not a comment or CDATA: a DOCTYPE and the like,
    /// with the declarations and comments nested in it.
    fn directive(&mut self, mut b: u8) -> Read<()> {
        let (mut quote, mut depth) = (0u8, 0i64);
        // The first byte is taken as it is; the ones after it are looked at.
        let mut first = true;
        loop {
            if !first {
                b = self.must()?;
                if quote == 0 && b == b'>' && depth == 0 {
                    return Ok(());
                }
            }
            if first {
                first = false;
                continue;
            }
            'handle: loop {
                if b == quote {
                    quote = 0;
                } else if quote != 0 {
                } else if b == b'\'' || b == b'"' {
                    quote = b;
                } else if b == b'>' {
                    depth -= 1;
                } else if b == b'<' {
                    for &want in b"!--" {
                        b = self.must()?;
                        if b != want {
                            depth += 1;
                            continue 'handle;
                        }
                    }
                    let (mut b0, mut b1) = (0u8, 0u8);
                    loop {
                        b = self.must()?;
                        if b0 == b'-' && b1 == b'-' && b == b'>' {
                            break;
                        }
                        (b0, b1) = (b1, b);
                    }
                }
                break;
            }
        }
    }

    fn raw(&mut self) -> Read<Option<Raw>> {
        if let Some(name) = self.to_close.take() {
            return Ok(Some(Raw::End(name)));
        }
        let Some(b) = self.getc() else {
            return Ok(None);
        };
        if b != b'<' {
            self.unget();
            return Ok(Some(Raw::Text(self.text(None, false)?)));
        }
        match self.must()? {
            b'/' => {
                let name = self.ns_name()?;
                self.space();
                if self.must()? != b'>' {
                    return Err(Bad);
                }
                Ok(Some(Raw::End(name)))
            }
            b'?' => {
                let target = self.name()?;
                self.space();
                let start = self.at;
                let mut b0 = 0;
                loop {
                    let b = self.must()?;
                    if b0 == b'?' && b == b'>' {
                        break;
                    }
                    b0 = b;
                }
                if target == "xml" {
                    let content = &self.data[start..self.at - 2];
                    let version = declared("version", content);
                    let encoding = declared("encoding", content);
                    if !version.is_empty() && version != b"1.0"
                        || !encoding.is_empty() && !encoding.eq_ignore_ascii_case(b"utf-8")
                    {
                        return Err(Bad);
                    }
                }
                Ok(Some(Raw::Other))
            }
            b'!' => match self.must()? {
                b'-' => {
                    if self.must()? != b'-' {
                        return Err(Bad);
                    }
                    let (mut b0, mut b1) = (0u8, 0u8);
                    loop {
                        let b = self.must()?;
                        if b0 == b'-' && b1 == b'-' {
                            if b != b'>' {
                                return Err(Bad); // "--" in a comment
                            }
                            return Ok(Some(Raw::Other));
                        }
                        (b0, b1) = (b1, b);
                    }
                }
                b'[' => {
                    for &want in b"CDATA[" {
                        if self.must()? != want {
                            return Err(Bad);
                        }
                    }
                    Ok(Some(Raw::Text(self.text(None, true)?)))
                }
                b => {
                    self.directive(b)?;
                    Ok(Some(Raw::Other))
                }
            },
            _ => {
                self.unget();
                self.start().map(Some)
            }
        }
    }

    fn start(&mut self) -> Read<Raw> {
        let name = self.ns_name()?;
        let mut attrs = Vec::new();
        loop {
            self.space();
            match self.must()? {
                b'/' => {
                    if self.must()? != b'>' {
                        return Err(Bad);
                    }
                    self.to_close = Some(name.clone());
                    break;
                }
                b'>' => break,
                _ => self.unget(),
            }
            let attr = self.ns_name()?;
            self.space();
            if self.must()? != b'=' {
                return Err(Bad);
            }
            self.space();
            let quote = self.must()?;
            if quote != b'"' && quote != b'\'' {
                return Err(Bad);
            }
            let value = self.text(Some(quote), false)?;
            attrs.push(Attr { name: attr, value });
        }
        Ok(Raw::Start(name, attrs))
    }

    fn translate(&self, n: &mut Name, element: bool) {
        match n.space.as_str() {
            "xmlns" => return,
            "" if !element => return,
            "xml" => n.space = XML_URL.into(),
            "" if n.local == "xmlns" => return,
            _ => {}
        }
        if let Some(v) = self.ns.get(&n.space) {
            n.space = v.clone();
        }
    }

    fn declare(&mut self, prefix: &str, url: &str) {
        let old = self.ns.insert(prefix.to_string(), url.to_string());
        self.stack.push(Level::Ns(prefix.to_string(), old));
    }

    fn end(&mut self, name: &Name) -> Read<()> {
        match self.stack.pop() {
            Some(Level::Element(open)) if open.local == name.local && open.space == name.space => {}
            _ => return Err(Bad),
        }
        while let Some(Level::Ns(..)) = self.stack.last() {
            if let Some(Level::Ns(prefix, old)) = self.stack.pop() {
                match old {
                    Some(url) => self.ns.insert(prefix, url),
                    None => self.ns.remove(&prefix),
                };
            }
        }
        Ok(())
    }

    /// The next token with its namespaces resolved, or None at the end of the file.
    pub fn token(&mut self) -> Read<Option<Token>> {
        let Some(raw) = self.raw()? else {
            // Every element has to be closed.
            if !self.stack.is_empty() {
                return Err(Bad);
            }
            return Ok(None);
        };
        Ok(Some(match raw {
            Raw::Start(mut name, mut attrs) => {
                for a in &attrs {
                    if a.name.space == "xmlns" {
                        self.declare(&a.name.local, &a.value);
                    }
                    if a.name.space.is_empty() && a.name.local == "xmlns" {
                        self.declare("", &a.value);
                    }
                }
                self.stack.push(Level::Element(name.clone()));
                self.translate(&mut name, true);
                for a in &mut attrs {
                    self.translate(&mut a.name, false);
                }
                Token::Start(name, attrs)
            }
            Raw::End(name) => {
                self.end(&name)?;
                Token::End
            }
            Raw::Text(s) => Token::Text(s),
            Raw::Other => Token::Other,
        }))
    }
}
