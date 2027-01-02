//! Bibles from tab-separated tables: STEPBible's tagged texts, MACULA's word tables and the Berean
//! Standard Bible's translation tables, and cross-reference lists.
use super::builder::{Builder, Doc, attr, norm_strong, strip_tags};
use super::numbering;
use super::osis::osis_verse;
use super::usfm::book_code;
use regex::Regex;
use std::collections::{BTreeMap, HashMap};
use std::sync::LazyLock;

fn regex(r: &str) -> Regex {
    // The patterns are constants.
    Regex::new(r).unwrap()
}

/// Lines without their "\n" or "\r\n".
fn lines(s: &str) -> impl Iterator<Item = &str> {
    s.strip_suffix('\n')
        .unwrap_or(s)
        .split('\n')
        .map(|l| l.strip_suffix('\r').unwrap_or(l))
}

fn first<'a>(a: &'a str, b: &'a str) -> &'a str {
    if a.is_empty() { b } else { a }
}

/// Drops a letter suffix: H1254A becomes H1254.
fn base_strong(s: Option<String>) -> String {
    let s = s.unwrap_or_default();
    let digits = s.trim_end_matches(|c: char| c.is_ascii_alphabetic());
    if digits.starts_with(['H', 'G'])
        && digits.len() > 1
        && digits[1..].bytes().all(|b| b.is_ascii_digit())
    {
        digits.to_string()
    } else {
        s
    }
}

/// The value of HTML's four escapes, and the text without them, in one pass.
pub(super) fn unescape(s: &str) -> String {
    const ESCAPES: [(&str, char); 4] = [
        ("&amp;", '&'),
        ("&lt;", '<'),
        ("&gt;", '>'),
        ("&quot;", '"'),
    ];
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        match ESCAPES.iter().find(|(e, _)| rest.starts_with(e)) {
            Some((e, c)) => {
                out.push(*c);
                rest = &rest[e.len()..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// A STEPBible book abbreviation that differs from OSIS IDs and aliases.
pub(super) fn step_book(name: &str) -> &str {
    match name {
        "Exo" => "Exod",
        "Deu" => "Deut",
        "Jdg" => "Judg",
        "Rut" => "Ruth",
        "1Ki" => "1Kgs",
        "2Ki" => "2Kgs",
        "Sng" => "Song",
        "Ezk" => "Ezek",
        "Jol" => "Joel",
        "Amo" => "Amos",
        "Oba" => "Obad",
        "Jon" => "Jonah",
        "Nam" => "Nah",
        "Mrk" => "Mark",
        "Jhn" => "John",
        "Php" => "Phil",
        "1Jn" => "1John",
        "2Jn" => "2John",
        "3Jn" => "3John",
        "Jud" => "Jude",
        "Psa" => "Ps",
        "Pro" => "Prov",
        "Ecc" => "Eccl",
        "Est" => "Esth",
        "Mat" => "Matt",
        "Luk" => "Luke",
        "Act" => "Acts",
        "1Co" => "1Cor",
        "2Co" => "2Cor",
        "1Th" => "1Thess",
        "2Th" => "2Thess",
        "1Ti" => "1Tim",
        "2Ti" => "2Tim",
        "Tit" => "Titus",
        "Phm" => "Phlm",
        "1Pe" => "1Pet",
        "2Pe" => "2Pet",
        "Zep" => "Zeph",
        "Zec" => "Zech",
        "Ezr" => "Ezra",
        "1Ch" => "1Chr",
        "2Ch" => "2Chr",
        "1Sa" => "1Sam",
        "2Sa" => "2Sam",
        "Jos" => "Josh",
        n => n,
    }
}

/// STEPBible tagged texts (TAHOT and TAGNT), read in order.
pub fn step(files: &[&str]) -> Doc {
    static WORD: LazyLock<Regex> = LazyLock::new(|| {
        regex(r"^([1-3]?[A-Z][a-z]{1,2})\.([0-9]+)\.([0-9]+)[^#\t]*#[0-9]+=([^\t]*)\t")
    });
    let mut b = Builder::default();
    for file in files {
        let mut cur = -1;
        // The last word ended with a maqqef, so no space follows.
        let mut glue = false;
        for line in lines(file) {
            let Some(m) = WORD.captures(line) else {
                continue;
            };
            let f: Vec<&str> = line.split('\t').collect();
            let reference = format!("{}.{}.{}", step_book(&m[1]), &m[2], &m[3]);
            let id = match osis_verse(&reference) {
                Ok(id) => id,
                Err(e) => {
                    b.warn(format!("{}: {e}", &m[0]));
                    continue;
                }
            };
            let greek = id / 1_000_000 >= 40;
            let (mut sbl_only, mut flag) = (false, "");
            if greek {
                let na;
                (na, sbl_only, flag) = step_edition(&f, &m[4]);
                if !na && !sbl_only {
                    continue; // in neither the Nestle-Aland text nor the SBL edition
                }
            }
            if id != cur {
                b.start_verse(id, id);
                (cur, glue) = (id, true);
            }
            let w = step_fields(&f, greek);
            if w.word.is_empty() {
                continue;
            }
            let attrs: String = [
                ("s", &w.strong),
                ("m", &w.morph),
                ("g", &w.gloss),
                ("t", &w.translit),
                ("l", &w.lemma),
                ("u", &w.parts),
                ("p", &w.part_strongs),
            ]
            .iter()
            .map(|(name, value)| attr(name, value))
            .collect();
            if sbl_only {
                // Only the SBL edition has this word: it is in the markup, not in the text.
                b.open_span("y", attrs, true, false);
                b.add_text(&format!(" {}", w.word));
                b.close_span("y");
                glue = false;
                continue;
            }
            if !glue {
                b.add_text(" ");
            }
            b.open_span("w", attrs + &attr("e", flag), false, false);
            b.add_text(&w.word);
            b.close_span("w");
            glue = w.word.ends_with('־');
            if !w.strong.is_empty() {
                b.strong(&[w.strong]);
            }
        }
    }
    b.doc()
}

/// Which Greek reading a TAGNT word line belongs to, from its Editions column (the sixth): whether
/// NA27 or NA28 has the word, whether only the SBL edition has it, and "N" when a Nestle-Aland word
/// is not in the SBL edition. Without the column the Word Type decides: a capital N is a
/// Nestle-Aland word.
fn step_edition(f: &[&str], word_type: &str) -> (bool, bool, &'static str) {
    let Some(editions) = f.get(5).filter(|e| !e.trim().is_empty()) else {
        return (word_type.contains('N'), false, "");
    };
    let (mut na, mut sbl) = (false, false);
    for e in editions.split('+') {
        match e.split(['»', '«']).next().unwrap_or("").trim() {
            "NA27" | "NA28" => na = true,
            "SBL" => sbl = true,
            _ => {}
        }
    }
    (na, sbl && !na, if na && !sbl { "N" } else { "" })
}

#[derive(Default)]
struct Word {
    word: String,
    strong: String,
    morph: String,
    gloss: String,
    translit: String,
    lemma: String,
    parts: String,
    part_strongs: String,
}

fn step_fields(f: &[&str], greek: bool) -> Word {
    static BRACED: LazyLock<Regex> = LazyLock::new(|| regex(r"\{([HG][0-9]+[A-Za-z]?)\}"));
    static LEMMA: LazyLock<Regex> = LazyLock::new(|| regex(r"\{[HG][0-9]+[A-Za-z]?=([^=}]+)="));
    let get = |i: usize| f.get(i).map_or("", |s| s.trim());
    if greek {
        let (word, rest) = get(1).split_once(" (").unwrap_or((get(1), ""));
        let rest = rest.trim();
        let (num, morph) = get(3).split_once('=').unwrap_or((get(3), ""));
        let num = num.rsplit(['|', '«']).next().unwrap_or("");
        let lemma = get(4).split('=').next().unwrap_or("").trim();
        return Word {
            word: word.to_string(),
            strong: base_strong(norm_strong(num)),
            morph: morph.to_string(),
            gloss: get(2).to_string(),
            translit: rest.strip_suffix(')').unwrap_or(rest).to_string(),
            lemma: lemma.to_string(),
            ..Default::default()
        };
    }
    let mut w = Word {
        word: get(1).replace(['/', '\\'], ""),
        gloss: get(3).to_string(),
        morph: get(5).to_string(),
        translit: get(2).to_string(),
        ..Default::default()
    };
    if let Some(m) = BRACED.captures(get(4)) {
        w.strong = base_strong(norm_strong(&m[1]));
    }
    if let Some(m) = LEMMA.captures(get(11)) {
        w.lemma = m[1].trim().to_string();
    }
    let raw = get(1).replace('\\', "");
    if raw.contains('/') {
        let nums: Vec<String> = get(4)
            .split('/')
            .map(|p| {
                let n = p.trim().trim_matches(['{', '}']);
                if n.is_empty() {
                    String::new()
                } else {
                    base_strong(norm_strong(n))
                }
            })
            .collect();
        (w.parts, w.part_strongs) = (raw, nums.join("/"));
    }
    w
}

/// One row of a MACULA table, read by column name.
#[derive(Clone)]
struct Row<'a> {
    f: Vec<&'a str>,
}

struct Columns<'a>(HashMap<&'a str, usize>);

impl<'a> Columns<'a> {
    fn get(&self, row: &Row<'a>, name: &str) -> &'a str {
        self.0
            .get(name)
            .and_then(|&i| row.f.get(i))
            .map_or("", |s| s.trim())
    }
}

/// "MAT 1:1!3" as a verse.
fn macula_ref(s: &str) -> Option<i64> {
    let verse = s.split('!').next()?;
    let (code, numbers) = verse.split_once(' ')?;
    let (c, v) = numbers.split_once(':')?;
    let book = book_code(code);
    (book != 0)
        .then(|| numbering::make(book, c.parse().ok()?, v.parse().ok()?).ok())
        .flatten()
}

/// "0871a" or "976" as H871 or G976 (the extended letter dropped).
fn macula_strong(prefix: &str, s: &str) -> String {
    let s = s.trim();
    if s.is_empty() {
        return String::new();
    }
    base_strong(norm_strong(&format!("{prefix}{s}")))
}

/// MACULA tables (Greek, or the Westminster Leningrad Codex), read in order. Only columns whose
/// licence is clear are read: ref, text, after, lemma, strong, morph, gloss, english,
/// transliteration, strongnumberx, stronglemma and lang.
pub fn macula(files: &[&str], hebrew: bool) -> Doc {
    let mut b = Builder::default();
    for file in files {
        let mut cols = Columns(HashMap::new());
        // The verse and rows of the word being read: a Greek row is a word by itself, and the rows
        // of a Hebrew word share its reference.
        let mut word: Vec<Row> = vec![];
        let (mut id, mut key) = (0, "");
        let (mut current, mut glue) = (-1, true);
        let mut flush = |b: &mut Builder, cols: &Columns, id: i64, word: &mut Vec<Row>| {
            if word.is_empty() {
                return;
            }
            if id != current {
                b.start_verse(id, id);
                (current, glue) = (id, true);
            }
            glue = macula_word(b, cols, word, hebrew, glue);
            word.clear();
        };
        for (n, line) in lines(file).enumerate() {
            if n == 0 {
                let line = line.strip_prefix('\u{feff}').unwrap_or(line);
                cols.0 = line
                    .split('\t')
                    .enumerate()
                    .map(|(i, name)| (name.trim(), i))
                    .collect();
                continue;
            }
            if line.is_empty() {
                continue;
            }
            let row = Row {
                f: line.split('\t').collect(),
            };
            let reference = cols.get(&row, "ref");
            let Some(verse) = macula_ref(reference) else {
                b.warn(format!("{reference}: not a verse of the Bible"));
                continue;
            };
            if !hebrew || reference != key {
                flush(&mut b, &cols, id, &mut word);
                key = reference;
            }
            id = verse;
            word.push(row);
        }
        flush(&mut b, &cols, id, &mut word);
    }
    b.doc()
}

/// Writes one word as a <w> and says whether the next word follows with no space (after a maqqef).
fn macula_word(b: &mut Builder, cols: &Columns, rows: &[Row], hebrew: bool, glue: bool) -> bool {
    let get = |row: &Row, name: &str| cols.get(row, name).to_string();
    let head_row = &rows[0];
    let mut w = Word::default();
    if !hebrew {
        // The punctuation that follows (a space is trimmed away).
        w.word = (get(head_row, "text") + &get(head_row, "after"))
            .trim()
            .to_string();
        w.strong = macula_strong("G", &get(head_row, "strong"));
        w.morph = get(head_row, "morph");
        w.gloss = first(&get(head_row, "gloss"), &get(head_row, "english")).to_string();
        w.lemma = get(head_row, "lemma");
    } else {
        // The head of a word is its last part that is not a pronominal suffix (morphology starting
        // with S); the parts before it are prefixes. Only the head carries a Strong's number.
        let head = rows
            .iter()
            .rposition(|p| !cols.get(p, "morph").starts_with('S'))
            .unwrap_or(0);
        let (mut texts, mut glosses, mut translits, mut nums, mut morphs) =
            (vec![], vec![], vec![], vec![], vec![]);
        for (i, p) in rows.iter().enumerate() {
            let mut text = get(p, "text");
            if i == rows.len() - 1 {
                text += &get(p, "after"); // sof pasuq or maqqef
            }
            texts.push(text);
            glosses.push(first(&get(p, "english"), &get(p, "gloss")).to_string());
            let t = get(p, "transliteration");
            if !t.is_empty() {
                translits.push(t);
            }
            nums.push(if i == head {
                macula_strong("H", &get(p, "strongnumberx"))
            } else {
                String::new()
            });
            let m = get(p, "morph");
            if !m.is_empty() {
                morphs.push(m);
            }
        }
        let p = &rows[head];
        w.strong = nums[head].clone();
        w.lemma = first(&get(p, "lemma"), &get(p, "stronglemma")).to_string();
        w.translit = translits.join("/");
        w.gloss = glosses.join("/");
        let lang = get(p, "lang");
        w.morph = first(&lang, "H")
            .chars()
            .take(1)
            .flat_map(char::to_uppercase)
            .collect::<String>()
            + &morphs.join("/");
        w.word = texts.concat();
        if rows.len() > 1 {
            (w.parts, w.part_strongs) = (texts.join("/"), nums.join("/"));
        } else {
            w.gloss = glosses.swap_remove(0);
        }
    }
    if w.word.is_empty() {
        return glue;
    }
    let attrs: String = [
        ("s", &w.strong),
        ("m", &w.morph),
        ("g", &w.gloss),
        ("t", &w.translit),
        ("l", &w.lemma),
        ("u", &w.parts),
        ("p", &w.part_strongs),
    ]
    .iter()
    .map(|(name, value)| attr(name, value))
    .collect();
    if !glue {
        b.add_text(" ");
    }
    b.open_span("w", attrs, false, false);
    b.add_text(&w.word);
    b.close_span("w");
    let maqqef = w.word.ends_with('־');
    if !w.strong.is_empty() {
        b.strong(&[w.strong]);
    }
    maqqef
}

/// The Berean Standard Bible translation tables (bereanbible.com/bsb_tables.tsv, public domain;
/// docs/sources/bsb-tables.md): one row for each phrase of the BSB, in English order, with the
/// original word it translates. The columns used: 0 Heb Sort, 1 Greek Sort, 4 Language, 5 the
/// original word, 7 transliteration, 8 parsing, 10 and 11 Strong's (Hebrew, Greek), 12 the verse,
/// 13 heading, 15 paragraph, 17 text before, 18 the BSB phrase, 19 punctuation after, 20 closing
/// quote, 21 footnote, 22 text at the end.
pub fn bsb(file: &str) -> Doc {
    let mut b = Builder::default();
    let mut verse: Vec<(Vec<&str>, i64)> = vec![];
    let mut reference = "";
    for (n, line) in lines(file.trim_end_matches('\r')).enumerate() {
        let f: Vec<&str> = line.trim_end_matches('\r').split('\t').collect();
        if f.len() < 23 || n == 0 {
            continue; // the column names, or a short line
        }
        if !f[12].is_empty() {
            if !verse.is_empty() {
                bsb_verse(&mut b, reference, &verse);
                verse.clear();
            }
            reference = f[12].trim();
        }
        if reference.is_empty() {
            continue;
        }
        let key = f[if f[4] == "Greek" { 1 } else { 0 }].parse().unwrap_or(0);
        verse.push((f, key));
    }
    if !verse.is_empty() {
        bsb_verse(&mut b, reference, &verse);
    }
    b.doc()
}

fn bsb_text(s: &str) -> String {
    unescape(&strip_tags(s)).trim().to_string()
}

fn bsb_verse(b: &mut Builder, reference: &str, rows: &[(Vec<&str>, i64)]) {
    static REF: LazyLock<Regex> = LazyLock::new(|| regex(r"^(.+) ([0-9]+):([0-9]+)$"));
    let id = REF.captures(reference).and_then(|m| {
        let book = crate::verse::lookup(&m[1])?;
        numbering::make(book.number, m[2].parse().ok()?, m[3].parse().ok()?).ok()
    });
    let Some(id) = id else {
        b.warn(format!("{reference}: not a verse"));
        return;
    };
    // The place of each original word in the verse: its rank among the verse's original words.
    let mut order: Vec<usize> = (0..rows.len())
        .filter(|&i| !rows[i].0[5].is_empty())
        .collect();
    order.sort_by_key(|&i| rows[i].1);
    let place: HashMap<usize, usize> = order.iter().zip(1..).map(|(&i, p)| (i, p)).collect();
    let head = &rows[0].0;
    let heading = bsb_text(head[13]);
    if !heading.is_empty() {
        b.open_span("h", String::new(), true, true);
        b.add_text(&heading);
        b.close_span("h");
    }
    if !head[15].is_empty() {
        b.paragraph();
    }
    b.start_verse(id, id);
    // No space before the next word.
    let mut glue = true;
    for (i, (f, _)) in rows.iter().enumerate() {
        if i > 0 && !f[15].is_empty() {
            b.paragraph();
        }
        let before = f[17].trim();
        if !before.is_empty() && !before.contains('<') {
            if !glue {
                b.add_text(" ");
            }
            b.add_text(before);
            glue = true;
        }
        let phrase = f[18].trim().replace(['[', ']'], "");
        if !matches!(phrase.as_str(), "" | "-" | ". . ." | "vvv") {
            let mut attrs = String::new();
            if !f[5].is_empty() {
                let (prefix, num) = if f[4] == "Greek" {
                    ("G", f[11])
                } else {
                    ("H", f[10])
                };
                let num = num.trim();
                let strong = if num.is_empty() {
                    String::new()
                } else {
                    norm_strong(&format!("{prefix}{num}")).unwrap_or_default()
                };
                attrs = attr("s", &strong)
                    + &attr("o", &place.get(&i).copied().unwrap_or(0).to_string())
                    + &attr("ow", f[5])
                    + &attr("ot", f[7])
                    + &attr("om", f[8]);
                if !strong.is_empty() {
                    b.strong(&[strong]);
                }
            }
            if !glue {
                b.add_text(" ");
            }
            b.open_span("w", attrs, false, false);
            b.add_text(&phrase);
            b.close_span("w");
            glue = false;
        }
        // Punctuation and quote marks stick to the word before them.
        for s in [
            f[19].trim().to_string(),
            f[20].trim().to_string(),
            bsb_text(f[22]),
        ] {
            if !s.is_empty() {
                b.add_text(&s);
            }
        }
        let note = bsb_text(f[21]);
        if !note.is_empty() {
            b.open_span("f", String::new(), true, false);
            b.add_text(&note);
            b.close_span("f");
        }
        if !f[19].is_empty() || !f[20].is_empty() || !f[22].is_empty() {
            glue = false;
        }
    }
}

/// Tab-separated lines "from<TAB>to<TAB>votes" with OSIS references, as OpenBible.info publishes
/// them. Lines with fewer than one vote are left out; each verse keeps its best per_verse targets.
pub fn cross_references(file: &str, per_verse: usize) -> Doc {
    let mut by_verse: BTreeMap<i64, Vec<(i64, String, i64)>> = BTreeMap::new();
    let mut warnings = vec![];
    for (n, line) in (1..).zip(lines(file)) {
        let f: Vec<&str> = line.split('\t').collect();
        if f.len() < 2 || f[0].starts_with("From") || f[0].starts_with('#') {
            continue;
        }
        let mut votes = 1;
        if let Some(v) = f.get(2) {
            match v.trim().parse::<i64>() {
                Ok(v) if v >= 1 => votes = v,
                _ => continue,
            }
        }
        let (start, end) = f[1].trim().split_once('-').unwrap_or((f[1].trim(), ""));
        let (from, start) = match osis_verse(f[0].trim()).and_then(|a| Ok((a, osis_verse(start)?)))
        {
            Ok(both) => both,
            Err(e) => {
                warnings.push(format!("line {n}: {e}"));
                continue;
            }
        };
        let label = match osis_verse(end) {
            Ok(end) if end != start => numbering::format_range(start, end),
            _ => numbering::format(start),
        };
        by_verse
            .entry(from)
            .or_default()
            .push((start, label, votes));
    }
    let mut b = Builder::default();
    for (id, mut targets) in by_verse {
        targets.sort_by_key(|t| std::cmp::Reverse(t.2));
        if per_verse > 0 {
            targets.truncate(per_verse);
        }
        b.start_verse(id, id);
        for (i, (start, label, _)) in targets.iter().enumerate() {
            if i > 0 {
                b.add_text("; ");
            }
            b.open_span("r", attr("o", &numbering::osis(*start)), false, false);
            b.add_text(label);
            b.close_span("r");
        }
    }
    let mut doc = b.doc();
    if warnings.len() > 20 {
        let more = warnings.len() - 20;
        warnings.truncate(20);
        warnings.push(format!("and {more} more"));
    }
    warnings.append(&mut doc.warnings);
    doc.warnings = warnings;
    doc
}
