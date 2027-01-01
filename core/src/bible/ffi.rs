//! The C interface for Bibles (internal/bible/biblecore). Replies are JSON,
//! {"ok": ...} or {"err": "..."}, freed with gc_free.
use super::{
    dict, entries, fathers, gospels, helloao, import, leaf, lexicon, module, speakers, study,
    sword, tables, write,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json, to_value};
use std::borrow::Cow;
use std::collections::HashSet;
use std::ffi::{CStr, CString, c_char};
use std::panic::{AssertUnwindSafe, catch_unwind};

fn reply<T: Serialize>(f: impl FnOnce() -> Result<T, String>) -> *mut c_char {
    let v = match catch_unwind(AssertUnwindSafe(f)) {
        Ok(Ok(v)) => json!({"ok": v}),
        Ok(Err(e)) => json!({"err": e}),
        Err(_) => json!({"err": "reading the Bible stopped unexpectedly"}),
    };
    // JSON escapes NUL, so this cannot fail.
    CString::new(v.to_string()).unwrap_or_default().into_raw()
}

/// One request, named by its "op".
#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
enum Request {
    /// Reads source files into one set of verses.
    Import {
        files: Vec<String>,
        /// osis, usfm or usx; empty to detect from each file.
        format: String,
    },
    /// Verse entries in OSIS, ThML, GBF or plain text.
    Entries {
        markup: String,
        entries: Vec<entries::Entry>,
    },
    /// Dictionary entries.
    Definitions {
        source_type: String,
        entries: Vec<String>,
    },
    /// STEPBible tagged texts: the data is the files one after another, sizes their lengths.
    Step {
        sizes: Vec<usize>,
    },
    /// MACULA tables, as Step.
    Macula {
        sizes: Vec<usize>,
        hebrew: bool,
    },
    /// The Berean Standard Bible tables, in the data.
    Bsb,
    /// A cross-reference list, in the data.
    CrossReferences {
        per_verse: usize,
    },
    ModuleOpen {
        path: String,
    },
    ModuleClose {
        handle: u64,
    },
    ModuleRead {
        handle: u64,
        start: i64,
        end: i64,
    },
    /// Converts verse numbers into (from_other) or out of the module's numbering.
    ModuleMap {
        handle: u64,
        ids: Vec<i64>,
        other: String,
        versification: String,
        from_other: bool,
    },
    ModuleMatch {
        handle: u64,
        q: String,
        mode: String,
    },
    ModuleSearch {
        handle: u64,
        query: String,
        start: i64,
        end: i64,
        limit: i64,
    },
    ModuleSearchStrong {
        handle: u64,
        number: String,
        start: i64,
        end: i64,
        limit: i64,
    },
    ModuleTextChars {
        handle: u64,
    },
    /// The verses with a phrase of words, by dictionary form and grammar.
    Grammar {
        handle: u64,
        words: Vec<study::Query>,
        start: i64,
        end: i64,
        limit: usize,
    },
    /// Each verse's words with the dictionary word in each.
    Lexemes {
        handle: u64,
        start: i64,
        end: i64,
    },
    CountWords {
        handle: u64,
        books: Vec<i64>,
        strongs: HashSet<String>,
    },
    Spread {
        handle: u64,
        strong: String,
        start: i64,
        end: i64,
    },
    /// The tagged words of verses, matched with the original words behind them.
    Words {
        verses: Vec<study::Pair>,
    },
    StrongCounts {
        handle: u64,
        start: i64,
        end: i64,
    },
    Renderings {
        handle: u64,
        number: String,
        start: i64,
        end: i64,
    },
    /// Dictionary entries by Strong's number or folded word.
    Lookup {
        handle: u64,
        strong: String,
        word: String,
        prefix: bool,
        limit: i64,
    },
    LookupEnglish {
        handle: u64,
        english: String,
        limit: usize,
    },
    ByTranslit {
        handle: u64,
        word: String,
    },
    /// A Free Use Bible API complete.json, in the data, as USFM files.
    HelloaoUsfm,
    /// The Open Scriptures Hebrew Lexicon's index and lexicon, one after another in the data.
    Bdb {
        sizes: Vec<usize>,
    },
    /// A STEPBible brief lexicon, in the data.
    StepLexicon {
        meanings: bool,
    },
    /// Fills a new module file.
    /// One part of a module, in the data, where it is read as it stands rather than held twice.
    ModuleWrite {
        path: String,
    },
    /// A module's .conf file, in the data.
    SwordConf,
    /// Rewrites an entry's excerpt records, keeping the translators allowed.
    Excerpts {
        entry: String,
        keep: Option<Vec<bool>>,
    },
    /// The Church Fathers commentary's table of translators, in the data.
    Translators,
    /// Turns the .leaf documents in the data into commentaries and cross-reference sets.
    LeafConvert,
    /// The accounts the Gospels share that are told in these verses.
    GospelParallels {
        start: i64,
        end: i64,
    },
    /// Who speaks in these verses and has q in their name.
    Speakers {
        q: String,
        start: i64,
        end: i64,
    },
    /// The one speaker a name means.
    Speaker {
        name: String,
    },
    /// Whether the speaker speaks in each [first, last] span.
    SpeakerSays {
        name: String,
        spans: Vec<(i64, i64)>,
    },
    SwordCheck(sword::Module),
    SwordWalk(sword::Module),
    SwordDict(sword::DictModule),
    SwordEnglishMap {
        versification: String,
    },
}

/// Cuts data into files of the given sizes.
fn split<'a>(data: &'a [u8], sizes: &[usize]) -> Result<Vec<Cow<'a, str>>, String> {
    let mut rest = data;
    sizes
        .iter()
        .map(|&n| {
            let (file, more) = rest.split_at_checked(n).ok_or("bible: short data")?;
            rest = more;
            Ok(String::from_utf8_lossy(file))
        })
        .collect()
}

fn run(request: &[u8], data: &[u8]) -> Result<Value, String> {
    let value = |r: Result<Value, serde_json::Error>| r.map_err(|e| e.to_string());
    match serde_json::from_slice(request).map_err(|e| e.to_string())? {
        Request::Import { files, format } => value(to_value(import::files(&files, &format)?)),
        Request::ModuleOpen { path } => value(to_value(module::open(path)?)),
        Request::ModuleClose { handle } => {
            module::close(handle);
            Ok(Value::Null)
        }
        Request::ModuleRead { handle, start, end } => {
            value(to_value(module::read(handle, start, end)?))
        }
        Request::ModuleMap {
            handle,
            ids,
            other,
            versification,
            from_other,
        } => value(to_value(module::map(
            handle,
            &ids,
            &other,
            &versification,
            from_other,
        )?)),
        Request::ModuleMatch { handle, q, mode } => {
            value(to_value(module::matching(handle, &q, &mode)?))
        }
        Request::ModuleSearch {
            handle,
            query,
            start,
            end,
            limit,
        } => value(to_value(module::search(handle, &query, start, end, limit)?)),
        Request::ModuleSearchStrong {
            handle,
            number,
            start,
            end,
            limit,
        } => value(to_value(module::search_strong(
            handle, &number, start, end, limit,
        )?)),
        Request::ModuleTextChars { handle } => value(to_value(module::text_chars(handle)?)),
        Request::Grammar {
            handle,
            words,
            start,
            end,
            limit,
        } => value(to_value(study::grammar(handle, &words, start, end, limit)?)),
        Request::Lexemes { handle, start, end } => {
            value(to_value(study::lexemes(handle, start, end)?))
        }
        Request::CountWords {
            handle,
            books,
            strongs,
        } => value(to_value(study::count(handle, &books, &strongs)?)),
        Request::Spread {
            handle,
            strong,
            start,
            end,
        } => value(to_value(study::spread(handle, &strong, start, end)?)),
        Request::Words { verses } => value(to_value(study::words(&verses))),
        Request::StrongCounts { handle, start, end } => {
            value(to_value(study::strong_counts(handle, start, end)?))
        }
        Request::Renderings {
            handle,
            number,
            start,
            end,
        } => value(to_value(study::renderings(handle, &number, start, end)?)),
        Request::Lookup {
            handle,
            strong,
            word,
            prefix,
            limit,
        } => value(to_value(dict::lookup(
            handle, &strong, &word, prefix, limit,
        )?)),
        Request::LookupEnglish {
            handle,
            english,
            limit,
        } => value(to_value(dict::english(handle, &english, limit)?)),
        Request::ByTranslit { handle, word } => value(to_value(dict::by_translit(handle, &word)?)),
        Request::HelloaoUsfm => value(to_value(helloao::convert(data)?)),
        Request::Bdb { sizes } => match &split(data, &sizes)?[..] {
            [index, text] => value(to_value(lexicon::bdb(index, text)?)),
            _ => Err("bible: the lexicon is two files".into()),
        },
        Request::StepLexicon { meanings } => value(to_value(lexicon::step(
            &String::from_utf8_lossy(data),
            meanings,
        ))),
        Request::ModuleWrite { path } => {
            let part = serde_json::from_slice(data).map_err(|e| format!("bible: {e}"))?;
            write::write(&path, &part)?;
            Ok(Value::Null)
        }
        Request::SwordConf => value(to_value(sword::parse_conf(&String::from_utf8_lossy(data))?)),
        Request::Excerpts { entry, keep } => {
            value(to_value(fathers::label(&entry, keep.as_deref())))
        }
        Request::Translators => value(to_value(fathers::translators(data)?)),
        Request::LeafConvert => {
            let files: Vec<leaf::File> =
                serde_json::from_slice(data).map_err(|e| format!("bible: {e}"))?;
            value(to_value(leaf::convert(&files)?))
        }
        Request::GospelParallels { start, end } => value(to_value(gospels::parallels(start, end))),
        Request::Speakers { q, start, end } => value(to_value(speakers::list(&q, start, end))),
        Request::Speaker { name } => value(to_value(speakers::lookup(&name)?)),
        Request::SpeakerSays { name, spans } => value(to_value(speakers::says(&name, &spans))),
        Request::Entries { markup, entries } => {
            value(to_value(entries::verses(&markup, &entries)?))
        }
        Request::Definitions {
            source_type,
            entries,
        } => value(to_value(entries::definitions(&source_type, &entries))),
        Request::Step { sizes } => {
            let files = split(data, &sizes)?;
            let files: Vec<&str> = files.iter().map(Cow::as_ref).collect();
            value(to_value(tables::step(&files)))
        }
        Request::Macula { sizes, hebrew } => {
            let files = split(data, &sizes)?;
            let files: Vec<&str> = files.iter().map(Cow::as_ref).collect();
            value(to_value(tables::macula(&files, hebrew)))
        }
        Request::Bsb => value(to_value(tables::bsb(&String::from_utf8_lossy(data)))),
        Request::CrossReferences { per_verse } => value(to_value(tables::cross_references(
            &String::from_utf8_lossy(data),
            per_verse,
        ))),
        Request::SwordCheck(m) => value(to_value(sword::check(&m)?)),
        Request::SwordWalk(m) => value(to_value(sword::walk(&m)?)),
        Request::SwordDict(m) => value(to_value(sword::walk_dict(&m)?)),
        Request::SwordEnglishMap { versification } => {
            value(to_value(sword::english_map(&versification)?))
        }
    }
}

/// Runs one Bible request.
///
/// # Safety
/// request is a C string, and data points to len bytes (or len is 0); both outlive the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gc_bible(
    request: *const c_char,
    data: *const u8,
    len: usize,
) -> *mut c_char {
    reply(|| {
        // SAFETY: the caller's promise above.
        let (request, data) = unsafe {
            let data = if len == 0 {
                &[][..]
            } else {
                std::slice::from_raw_parts(data, len)
            };
            (CStr::from_ptr(request).to_bytes(), data)
        };
        run(request, data)
    })
}
