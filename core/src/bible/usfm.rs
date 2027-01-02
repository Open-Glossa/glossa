//! USFM 3 import, as internal/bible/usfm.go. USX shares USFM's styles ("markers"), so both
//! importers feed this handler.
use super::builder::{Builder, attr, norm_strong};
use super::numbering;
use std::collections::HashMap;

/// USFM book codes in the order of verse book numbers, from 1.
const CODES: &str = "GEN EXO LEV NUM DEU JOS JDG RUT 1SA 2SA 1KI 2KI 1CH 2CH EZR NEH EST JOB PSA PRO ECC SNG \
    ISA JER LAM EZK DAN HOS JOL AMO OBA JON MIC NAM HAB ZEP HAG ZEC MAL MAT MRK LUK JHN ACT ROM \
    1CO 2CO GAL EPH PHP COL 1TH 2TH 1TI 2TI TIT PHM HEB JAS 1PE 2PE 1JN 2JN 3JN JUD REV \
    TOB JDT ESG WIS SIR BAR LJE S3Y SUS BEL 1MA 2MA 3MA 4MA MAN 1ES 2ES PS2";

const HEADER: &str = "ide h h1 h2 h3 toc1 toc2 toc3 toca1 toca2 toca3 mt mt1 mt2 mt3 mt4 mte mte1 mte2 \
    imt imt1 imt2 is is1 is2 ip ipi im imi ipq imq ipr iq iq1 iq2 ib ili ili1 ili2 iot io io1 io2 io3 \
    iex imte ie rem usfm sts cl cp restore periph";
const HEADING: &str = "s s1 s2 s3 s4 ms ms1 ms2 ms3 mr sr r d sp qa cd sd sd1 sd2";
const PARA: &str = "p m po pr cls pmo pm pmc pmr pi pi1 pi2 pi3 mi nb pc ph ph1 ph2 b q q1 q2 q3 q4 \
    qr qc qm qm1 qm2 qd lh li li1 li2 li3 lf lim lim1 lim2 tr th1 th2 th3 thr1 thr2 tc1 tc2 tc3 tc4 \
    tcr1 tcr2 tcr3 pb";
const NOTE_INNER: &str = "fr ft fq fqa fk fl fw fp fv fdc fm xo xk xq xt xta xop xot xnt xdc";
const SKIP_CHAR: &str = "ca va vp fig jmp";
const PASS_CHAR: &str = "nd bk pn png addpn qs qac sls tl dc k ord sig lit it bd bdit em no sc sup rb \
    pro wg wh wa ndx rq litl lik liv liv1 liv2";

fn has(set: &str, style: &str) -> bool {
    set.split_whitespace().any(|s| s == style)
}

/// The verse book number of a code as written, or 0.
pub fn book_code(code: &str) -> i64 {
    CODES
        .split_whitespace()
        .position(|c| c == code)
        .map_or(0, |i| i as i64 + 1)
}

/// Whether style (without its backslash) is a paragraph style that is read.
pub fn is_paragraph(style: &str) -> bool {
    has(PARA, style)
}

fn char_tag(style: &str) -> Option<&'static str> {
    match style {
        "wj" => Some("j"),
        "add" => Some("add"),
        _ => None,
    }
}

fn is_note(marker: &str) -> bool {
    matches!(marker, "f" | "fe" | "x" | "ef" | "ex")
}

#[derive(PartialEq, Default)]
enum Mode {
    #[default]
    Body,
    Header,
    Heading,
}

pub struct Handler<'a> {
    pub b: &'a mut Builder,
    book: i64,
    chapter: i64,
    /// The kind of the open paragraph.
    mode: Mode,
    /// "f" or "x" inside a note.
    note: Option<&'static str>,
    /// Inside a note's origin reference (\fr, \xo).
    note_skip: bool,
    skip_char: i64,
    /// Open character styles.
    chars: Vec<String>,
}

impl<'a> Handler<'a> {
    pub fn new(b: &'a mut Builder) -> Self {
        Handler {
            b,
            book: 0,
            chapter: 0,
            mode: Mode::Body,
            note: None,
            note_skip: false,
            skip_char: 0,
            chars: vec![],
        }
    }

    pub fn set_book(&mut self, code: &str) {
        self.end_para();
        self.b.end_verse();
        self.b.close_all();
        self.chars.clear();
        (self.book, self.chapter) = (book_code(&code.to_uppercase()), 0);
        if self.book == 0 {
            self.b.warn(format!("unknown USFM book {code:?} skipped"));
        }
        self.mode = Mode::Header;
    }

    pub fn set_chapter(&mut self, num: &str) {
        self.end_para();
        self.b.end_verse();
        match num.trim().parse() {
            Ok(n) => self.chapter = n,
            Err(_) => self.b.warn(format!("bad chapter number {num:?}")),
        }
    }

    pub fn start_verse(&mut self, num: &str) {
        self.end_para();
        if self.book == 0 || self.chapter == 0 {
            self.b.end_verse();
            if self.book != 0 {
                self.b
                    .warn(format!("verse {num} before any chapter skipped"));
            }
            return;
        }
        let (first, last) = verse_numbers(num);
        match (
            numbering::make(self.book, self.chapter, first),
            numbering::make(self.book, self.chapter, last),
        ) {
            (Ok(id), Ok(end)) if first >= 0 => self.b.start_verse(id, end),
            _ => {
                self.b.end_verse();
                let msg = format!("verse {num:?} in chapter {} skipped", self.chapter);
                self.b.warn(msg);
            }
        }
    }

    /// Starts a paragraph-level style. False for styles it does not know.
    pub fn para(&mut self, style: &str) -> bool {
        let (header, heading, para) = (has(HEADER, style), has(HEADING, style), has(PARA, style));
        if !header && !heading && !para {
            return false;
        }
        self.end_para();
        if header {
            self.mode = Mode::Header;
        } else if heading {
            let kind = if style == "d" { "psalm" } else { "" };
            self.b.open_span("h", attr("k", kind), true, true);
            self.mode = Mode::Heading;
        } else if style != "nb" {
            self.b.paragraph();
        }
        true
    }

    pub fn end_para(&mut self) {
        if self.mode == Mode::Heading {
            self.b.close_span("h");
        }
        self.mode = Mode::Body;
    }

    pub fn note_open(&mut self, style: &str) {
        let tag = if style.starts_with('x') || style == "ex" {
            "x"
        } else {
            "f"
        };
        self.note = Some(tag);
        self.b.open_span(tag, String::new(), true, false);
    }

    pub fn note_close(&mut self) {
        if let Some(tag) = self.note.take() {
            self.b.close_span(tag);
        }
        self.note_skip = false;
    }

    /// Starts a character style; attrs holds USFM 3 word attributes. False for styles it does not
    /// know.
    pub fn char_open(&mut self, style: &str, attrs: &HashMap<String, String>) -> bool {
        if self.note.is_some() && has(NOTE_INNER, style) {
            self.note_skip = style == "fr" || style == "xo";
            return true;
        }
        if has(SKIP_CHAR, style) {
            self.skip_char += 1;
        } else if style == "w" {
            self.word(attrs);
        } else if let Some(tag) = char_tag(style) {
            self.b.open_span(tag, String::new(), false, false);
        } else if !has(PASS_CHAR, style) {
            return false;
        }
        self.chars.push(style.to_string());
        true
    }

    fn word(&mut self, attrs: &HashMap<String, String>) {
        let get = |k: &str| attrs.get(k).map_or("", String::as_str);
        let nums: Vec<String> = get("strong")
            .split([',', ' '])
            .filter_map(norm_strong)
            .collect();
        self.b.strong(&nums);
        let a = attr("s", &nums.join(" ")) + &attr("m", get("x-morph"));
        self.b.open_span("w", a, false, false);
    }

    pub fn char_close(&mut self, style: &str) {
        if self.note.is_some() && has(NOTE_INNER, style) {
            self.note_skip = false;
            return;
        }
        let Some(i) = self.chars.iter().rposition(|c| c == style) else {
            return;
        };
        self.chars.remove(i);
        if has(SKIP_CHAR, style) {
            self.skip_char -= 1;
        } else if style == "w" {
            self.b.close_span("w");
        } else if let Some(tag) = char_tag(style) {
            self.b.close_span(tag);
        }
    }

    pub fn text(&mut self, s: &str) {
        if self.mode == Mode::Header || self.skip_char > 0 || self.note_skip || self.book == 0 {
            return;
        }
        self.b.add_text(s);
    }
}

/// "5", "1-2" or "3a".
fn verse_numbers(s: &str) -> (i64, i64) {
    match s.trim().split_once('-') {
        Some((a, z)) => (leading_int(a), leading_int(z)),
        None => {
            let n = leading_int(s.trim());
            (n, n)
        }
    }
}

fn leading_int(s: &str) -> i64 {
    let digits = s.len() - s.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    s[..digits].parse().unwrap_or(-1)
}

/// Parses one USFM file.
pub fn read(src: &str, b: &mut Builder) {
    let mut h = Handler::new(b);
    let mut t = Tokens { s: src, i: 0 };
    // A marker waiting for its argument: c, v, id or a note caller.
    let mut arg = String::new();
    // A \w being collected, whose attributes follow its text.
    let mut word: Option<String> = None;
    while let Some(token) = t.next() {
        let (marker, closing) = match token {
            Token::Text(text) => {
                let text = take_arg(&mut h, &mut arg, &text);
                match &mut word {
                    Some(w) => w.push_str(&text),
                    None => h.text(strip_attrs(&text, &h.chars)),
                }
                continue;
            }
            Token::Marker(m, closing) => (m, closing),
        };
        if let Some(w) = word.take() {
            let complete = marker == "w" && closing;
            flush_word(&mut h, &w, complete);
            if complete {
                continue;
            }
        }
        if !arg.is_empty() {
            take_arg(&mut h, &mut arg, "");
        }
        match marker {
            m if closing && is_note(m) => h.note_close(),
            m if closing => h.char_close(m),
            "id" | "c" | "v" => arg = marker.to_string(),
            m if is_note(m) => {
                h.note_open(m);
                arg = "caller".to_string();
            }
            "w" => word = Some(String::new()),
            m if m.ends_with("-s") || m.ends_with("-e") || m == "ts" => {}
            m => {
                if !h.para(m) && !h.char_open(m, &HashMap::new()) {
                    h.b.warn(format!("unknown USFM marker \\{m} kept as plain text"));
                }
            }
        }
    }
    if let Some(w) = word {
        flush_word(&mut h, &w, false);
    }
    h.end_para();
    h.b.end_verse();
    h.b.close_all();
}

/// Gives a waiting marker the first word of text and returns the rest.
fn take_arg(h: &mut Handler, arg: &mut String, text: &str) -> String {
    if arg.is_empty() {
        return text.to_string();
    }
    let text = text.trim_start_matches([' ', '\t', '\r', '\n']);
    let i = text.find([' ', '\t', '\r', '\n']).unwrap_or(text.len());
    let (val, rest) = text.split_at(i);
    match arg.as_str() {
        "id" => h.set_book(val),
        "c" => h.set_chapter(val),
        "v" => h.start_verse(val),
        _ => {}
    }
    arg.clear();
    rest.strip_prefix(' ').unwrap_or(rest).to_string()
}

/// Drops "|attributes" before the end of an open character style.
fn strip_attrs<'a>(text: &'a str, open: &[String]) -> &'a str {
    match text.find('|') {
        Some(i) if !open.is_empty() => &text[..i],
        _ => text,
    }
}

/// Writes a collected \w; complete says its closing marker was reached.
fn flush_word(h: &mut Handler, collected: &str, complete: bool) {
    let mut text = collected;
    let mut attrs = HashMap::new();
    if complete && let Some((t, a)) = collected.split_once('|') {
        (text, attrs) = (t, parse_attrs(a));
    }
    h.char_open("w", &attrs);
    h.text(text);
    if complete {
        h.char_close("w");
    }
}

/// USFM 3 attributes: key="value" pairs, or a bare default lemma.
fn parse_attrs(s: &str) -> HashMap<String, String> {
    let mut m = HashMap::new();
    let mut s = s.trim();
    if !s.contains('=') {
        m.insert("lemma".to_string(), s.to_string());
        return m;
    }
    while let Some((k, rest)) = s.split_once("=\"") {
        let (v, after) = rest.split_once('"').unwrap_or((rest, ""));
        m.insert(k.trim().to_string(), v.to_string());
        s = after.trim();
    }
    m
}

enum Token<'a> {
    /// A marker without "\" or "+", and whether it is a closing marker.
    Marker(&'a str, bool),
    Text(String),
}

struct Tokens<'a> {
    s: &'a str,
    i: usize,
}

impl<'a> Tokens<'a> {
    fn next(&mut self) -> Option<Token<'a>> {
        let s = self.s;
        let bytes = s.as_bytes();
        if self.i >= s.len() {
            return None;
        }
        if bytes[self.i] != b'\\' {
            let j = s[self.i..].find('\\').map_or(s.len(), |n| self.i + n);
            let text = plain(&s[self.i..j]);
            self.i = j;
            return Some(Token::Text(text));
        }
        let mut j = self.i + 1;
        if bytes.get(j) == Some(&b'+') {
            j += 1;
        }
        let start = j;
        while bytes
            .get(j)
            .is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'-')
        {
            j += 1;
        }
        let marker = &s[start..j];
        let mut closing = false;
        match bytes.get(j) {
            Some(b'*') => {
                closing = true;
                j += 1;
            }
            Some(b' ' | b'\n' | b'\t') => j += 1,
            Some(b'\r') if bytes.get(j + 1) == Some(&b'\n') => j += 2,
            _ => {}
        }
        self.i = j;
        if marker.ends_with("-s") || marker.ends_with("-e") {
            self.skip_milestone();
        }
        if marker.is_empty() {
            return Some(Token::Text("\\".to_string()));
        }
        Some(Token::Marker(marker, closing))
    }

    /// Passes over a milestone's attributes up to its closing "\*".
    fn skip_milestone(&mut self) {
        let rest = &self.s[self.i..];
        if let Some(end) = rest.find("\\*")
            && rest.find('\\') == Some(end)
        {
            self.i += end + 2;
        }
    }
}

/// Line breaks and "~" become spaces and "//" goes, in one pass like Go's strings.Replacer.
fn plain(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\r' => {
                chars.next_if_eq(&'\n');
                out.push(' ');
            }
            '\n' => out.push(' '),
            '~' => out.push('\u{a0}'),
            '/' if chars.next_if_eq(&'/').is_some() => {}
            c => out.push(c),
        }
    }
    out
}
