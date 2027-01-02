//! OSIS import, following the OSIS 2.1.1 user manual. Verses may be
//! containers or sID/eID milestones; an osisID listing several verses is a combined verse.
use super::builder::{Builder, attr, norm_strong, squeeze};
use super::numbering;
use super::xml::{self, Start, Token};

/// Elements whose text is kept without markup of their own.
const PASS: &str = "osis osisText div chapter lg l hi foreign seg divineName name inscription abbr catchWord \
    rdg list item label milestone lb speech speaker mentioned date index table row cell figure transChange w \
    q note title reference p verse entry";

/// What an element's end must undo.
enum Action {
    None,
    Header,
    Skip,
    End,
    Span(&'static str),
}

struct Osis<'a> {
    b: &'a mut Builder,
    stack: Vec<Action>,
    /// Depth inside <header>.
    header: usize,
    /// Depth inside elements whose text is dropped.
    skip: usize,
    title: Option<String>,
    name: String,
    language: String,
    /// Reading one SWORD entry: the verse is already known, so verse and book elements in the
    /// entry are ignored.
    fragment: bool,
}

/// Returns the title and language the source states.
pub fn read(src: &[u8], b: &mut Builder) -> Result<(String, String), String> {
    let out = decode(src, b, false);
    b.end_verse();
    b.close_all();
    out
}

/// Reads the markup of one verse entry into the verse the builder has open. Elements left open at
/// the end of the entry stay open, as OSIS milestones may continue.
pub fn read_fragment(s: &str, b: &mut Builder) -> Result<(), String> {
    decode(format!("<entry>{s}</entry>").as_bytes(), b, true).map(drop)
}

fn decode(src: &[u8], b: &mut Builder, fragment: bool) -> Result<(String, String), String> {
    let mut o = Osis {
        b,
        stack: vec![],
        header: 0,
        skip: 0,
        title: None,
        name: String::new(),
        language: String::new(),
        fragment,
    };
    xml::tokens(src, |t| match t {
        Token::Start(s) => {
            let a = o.start(&s);
            o.stack.push(a);
        }
        Token::End(name) => o.end(&name),
        Token::Text(s) => o.chars(&s),
    })
    .map_err(|e| format!("osis: {e}"))?;
    Ok((o.name, o.language))
}

impl Osis<'_> {
    fn start(&mut self, t: &Start) -> Action {
        let name = t.name.as_str();
        if self.header > 0 || name == "header" {
            self.header += 1;
            if name == "title" && self.name.is_empty() {
                self.title = Some(String::new());
            }
            return Action::Header;
        }
        match name {
            "osisText" => self.language = t.get("lang").to_string(),
            "verse" if self.fragment => {}
            "verse" => return self.verse(t),
            "w" => return self.word(t),
            "note" => {
                let tag = if t.get("type") == "crossReference" {
                    "x"
                } else {
                    "f"
                };
                self.b.open_span(tag, String::new(), true, false);
                return Action::Span(tag);
            }
            "title" => {
                let typ = t.get("type");
                if typ == "x-gen" || typ == "runningHead" {
                    self.skip += 1;
                    return Action::Skip;
                }
                let kind = if typ == "psalm" || t.get("canonical") == "true" {
                    "psalm"
                } else {
                    ""
                };
                self.b.open_span("h", attr("k", kind), true, false);
                return Action::Span("h");
            }
            "q" => return self.quote(t),
            "transChange" => {
                self.b.open_span("add", String::new(), false, false);
                return Action::Span("add");
            }
            "reference" => {
                self.b
                    .open_span("r", attr("o", t.get("osisRef")), false, false);
                return Action::Span("r");
            }
            "p" | "l" => {
                if t.get("eID").is_empty() {
                    self.b.paragraph();
                }
            }
            "lb" => self.b.add_text(" "),
            "div" => {
                let typ = t.get("type");
                if typ == "book" && !self.fragment {
                    return Action::End;
                }
                if (typ == "paragraph" || typ == "x-p") && t.get("eID").is_empty() {
                    self.b.paragraph();
                }
            }
            _ => {
                if !PASS.split_whitespace().any(|p| p == name) {
                    self.b
                        .warn(format!("unknown OSIS element <{name}> kept as plain text"));
                }
            }
        }
        Action::None
    }

    fn verse(&mut self, t: &Start) -> Action {
        if !t.get("eID").is_empty() {
            self.b.end_verse();
            return Action::None;
        }
        let ids: Vec<&str> = t.get("osisID").split_whitespace().collect();
        let (Some(first), Some(last)) = (ids.first(), ids.last()) else {
            self.b.warn("verse without an osisID ignored".to_string());
            return Action::None;
        };
        match (osis_verse(first), osis_verse(last)) {
            (Ok(a), Ok(z)) => self.b.start_verse(a, z),
            (a, z) => {
                let why: Vec<String> = [a.err(), z.err()].into_iter().flatten().collect();
                self.b.warn(format!(
                    "verse {:?} skipped: {}",
                    t.get("osisID"),
                    why.join("\n")
                ));
                self.b.end_verse();
                return Action::None;
            }
        }
        if t.get("sID").is_empty() {
            Action::End
        } else {
            Action::None
        }
    }

    fn word(&mut self, t: &Start) -> Action {
        let nums: Vec<String> = t
            .get("lemma")
            .split_whitespace()
            .filter_map(norm_strong)
            .collect();
        self.b.strong(&nums);
        let attrs = attr("s", &nums.join(" ")) + &attr("m", t.get("morph"));
        self.b.open_span("w", attrs, false, false);
        Action::Span("w")
    }

    /// Words of Christ, as a container or as sID/eID milestones.
    fn quote(&mut self, t: &Start) -> Action {
        let jesus = t.get("who") == "Jesus";
        if !t.get("eID").is_empty() {
            self.b.close_span("j");
        } else if jesus {
            self.b.open_span("j", String::new(), false, false);
            if t.get("sID").is_empty() {
                return Action::Span("j");
            }
        }
        Action::None
    }

    fn end(&mut self, name: &str) {
        match self.stack.pop().unwrap_or(Action::None) {
            Action::Header => {
                self.header -= 1;
                if name == "title"
                    && let Some(t) = self.title.take()
                {
                    self.name = squeeze(&t);
                }
            }
            Action::Skip => self.skip -= 1,
            Action::End => self.b.end_verse(),
            Action::Span(tag) => self.b.close_span(tag),
            Action::None => {}
        }
    }

    fn chars(&mut self, s: &str) {
        if self.header > 0 {
            if let Some(t) = &mut self.title {
                t.push_str(s);
            }
        } else if self.skip == 0 {
            self.b.add_text(s);
        }
    }
}

/// "Gen.1.1", ignoring a work prefix such as "KJV:".
pub fn osis_verse(r: &str) -> Result<i64, String> {
    let r = r.split_once(':').map_or(r, |(_, after)| after);
    let p: Vec<&str> = r.split('.').collect();
    if p.len() < 3 {
        return Err("not a verse reference".to_string());
    }
    let b = crate::verse::lookup(p[0]).ok_or_else(|| format!("unknown book {:?}", p[0]))?;
    let c = p[1].parse::<i64>();
    let v = p[2]
        .trim_end_matches(['a', 'b', 'c', 'd', 'e', 'f', 'g', 'h', '!'])
        .parse::<i64>();
    let (Ok(c), Ok(v)) = (c, v) else {
        return Err("bad numbers".to_string());
    };
    numbering::make(b.number, c, v)
}
