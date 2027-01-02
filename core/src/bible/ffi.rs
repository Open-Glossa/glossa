//! The C interface for Bibles (internal/bible/biblecore). Replies are JSON,
//! {"ok": ...} or {"err": "..."}, freed with gc_free.
use super::{
    builder, catalogue, dict, entries, fathers, gospels, helloao, import, install, language, leaf,
    lexicon, library, module, reference, speakers, study, sword, tables, write,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::borrow::Cow;
use std::collections::HashSet;
use std::ffi::{CStr, CString, c_char};
use std::panic::{AssertUnwindSafe, catch_unwind};

/// The reply to one request. f gives its result as JSON text: a value tree of a whole Bible, or of the words behind one, takes
/// several times the memory, more than a phone has.
fn reply(f: impl FnOnce() -> Result<String, String>) -> *mut c_char {
    let mut out = match catch_unwind(AssertUnwindSafe(f)) {
        Ok(Ok(v)) => {
            let mut out = v;
            out.insert_str(0, "{\"ok\":");
            out.push('}');
            out
        }
        Ok(Err(e)) => json!({"err": e}).to_string(),
        Err(_) => json!({"err": "reading the Bible stopped unexpectedly"}).to_string(),
    };
    out.shrink_to_fit();
    // JSON escapes NUL, so this cannot fail.
    CString::new(out).unwrap_or_default().into_raw()
}

fn value<T: Serialize>(v: T) -> Result<String, String> {
    serde_json::to_string(&v).map_err(|e| e.to_string())
}

/// One request, named by its "op".
#[derive(Deserialize)]
struct ModuleId {
    module: String,
}

/// A command's result, or why it failed.
#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
enum Reply<T> {
    Result(T),
    Failure(library::Failure),
}

impl<T> From<Result<T, library::Failure>> for Reply<T> {
    fn from(r: Result<T, library::Failure>) -> Self {
        match r {
            Ok(result) => Reply::Result(result),
            Err(failure) => Reply::Failure(failure),
        }
    }
}

/// What a module is made from.
#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
enum Source {
    /// Source files, read into one set of verses.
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
    /// STEPBible tagged texts: the data is the files one after another, sizes their lengths.
    Step { sizes: Vec<usize> },
    /// MACULA tables, as Step.
    Macula { sizes: Vec<usize>, hebrew: bool },
    /// The Berean Standard Bible tables, in the data.
    Bsb,
    /// A cross-reference list, in the data.
    CrossReferences { per_verse: usize },
}

impl Source {
    fn read(self, data: &[u8]) -> Result<builder::Doc, String> {
        Ok(match self {
            Source::Import { files, format } => import::files(&files, &format)?,
            Source::Entries { markup, entries } => entries::verses(&markup, &entries)?,
            Source::Step { sizes } => {
                let files = split(data, &sizes)?;
                let files: Vec<&str> = files.iter().map(Cow::as_ref).collect();
                tables::step(&files)
            }
            Source::Macula { sizes, hebrew } => {
                let files = split(data, &sizes)?;
                let files: Vec<&str> = files.iter().map(Cow::as_ref).collect();
                tables::macula(&files, hebrew)
            }
            Source::Bsb => tables::bsb(&String::from_utf8_lossy(data)),
            Source::CrossReferences { per_verse } => {
                tables::cross_references(&String::from_utf8_lossy(data), per_verse)
            }
        })
    }
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
enum Request {
    /// Reads a source and writes it as a module file.
    Install {
        from: Source,
        options: Box<install::Options>,
    },
    /// Dictionary entries.
    Definitions {
        source_type: String,
        entries: Vec<String>,
    },
    ModuleOpen {
        path: String,
    },
    /// Closes the module at a path, or every module in a folder.
    ModuleRelease {
        path: String,
    },
    /// The installed modules of a kind, or all of them.
    Modules {
        dir: String,
        kind: String,
    },
    /// A passage of one module, or why not.
    Passage {
        dir: String,
        module: String,
        r#ref: String,
        base: String,
        markup: bool,
    },
    /// bible.search, or why not.
    Search {
        dir: String,
        query: library::Query,
    },
    /// reference.for_passage, or why not.
    ForPassage {
        dir: String,
        query: reference::ForPassage,
    },
    /// lexicon.lookup, or why not.
    LexiconLookup {
        dir: String,
        query: reference::Lookup,
    },
    /// word.study, or why not.
    WordStudy {
        dir: String,
        query: reference::WordStudy,
    },
    TextSize {
        dir: String,
        query: ModuleId,
    },
    Remove {
        dir: String,
        query: ModuleId,
    },
    SetLicence {
        dir: String,
        query: library::SetLicence,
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
    /// Dictionary entries by Strong's number or folded word.
    Lookup {
        handle: u64,
        strong: String,
        word: String,
        prefix: bool,
        limit: i64,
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
    /// The licence a module's .conf states.
    SwordLicence {
        conf: sword::Conf,
    },
    /// Whether the module can be read, and why not.
    SwordSupported {
        conf: sword::Conf,
    },
    /// A source's catalogue, in the data.
    Catalogue {
        source: catalogue::Source,
    },
    /// CrossWire's list of repositories, in the data.
    MasterList,
    /// The items a more preferred source also offers.
    Duplicates {
        items: Vec<catalogue::Listed>,
        order: Vec<String>,
    },
    /// A language code's tag and English name.
    Language {
        code: String,
        name: String,
    },
    /// The Creative Commons licence a copyright page, in the data, links to.
    CcFromPage,
    /// Rewrites an entry's excerpt records, keeping the translators allowed.
    Excerpts {
        entry: String,
        keep: Option<Vec<bool>>,
    },
    /// The Church Fathers commentary's table of translators, in the data.
    Translators,
    /// Reads .leaf files into commentaries and cross-reference sets.
    LeafConvert {
        files: Vec<String>,
    },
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

fn run(request: &[u8], data: &[u8]) -> Result<String, String> {
    match serde_json::from_slice(request).map_err(|e| e.to_string())? {
        Request::ModuleOpen { path } => value(module::open(path)?),
        Request::ModuleRelease { path } => {
            module::release(&path);
            value(())
        }
        Request::Modules { dir, kind } => value(library::list(&dir, &kind)?),
        Request::Passage {
            dir,
            module,
            r#ref,
            base,
            markup,
        } => match library::read(&dir, &module, &r#ref, &base, markup) {
            Ok(read) => value(json!({"read": read})),
            Err(failure) => value(json!({"failure": failure})),
        },
        Request::Search { dir, query } => match library::search(&dir, &query) {
            Ok(search) => value(json!({"search": search})),
            Err(failure) => value(json!({"failure": failure})),
        },
        Request::ForPassage { dir, query } => {
            value(Reply::from(reference::for_passage(&dir, &query)))
        }
        Request::LexiconLookup { dir, query } => {
            value(Reply::from(reference::lookup(&dir, &query)))
        }
        Request::WordStudy { dir, query } => {
            value(Reply::from(reference::word_study(&dir, &query)))
        }
        Request::TextSize { dir, query } => {
            value(Reply::from(library::text_size(&dir, &query.module)))
        }
        Request::Remove { dir, query } => value(Reply::from(library::remove(&dir, &query.module))),
        Request::SetLicence { dir, query } => {
            value(Reply::from(library::set_licence(&dir, &query)))
        }
        Request::ModuleClose { handle } => {
            module::close(handle);
            value(())
        }
        Request::ModuleRead { handle, start, end } => value(module::read(handle, start, end)?),
        Request::ModuleMap {
            handle,
            ids,
            other,
            versification,
            from_other,
        } => value(module::map(
            handle,
            &ids,
            &other,
            &versification,
            from_other,
        )?),
        Request::ModuleSearchStrong {
            handle,
            number,
            start,
            end,
            limit,
        } => value(module::search_strong(handle, &number, start, end, limit)?),
        Request::ModuleTextChars { handle } => value(module::text_chars(handle)?),
        Request::Grammar {
            handle,
            words,
            start,
            end,
            limit,
        } => value(study::grammar(handle, &words, start, end, limit)?),
        Request::Lexemes { handle, start, end } => value(study::lexemes(handle, start, end)?),
        Request::CountWords {
            handle,
            books,
            strongs,
        } => value(study::count(handle, &books, &strongs)?),
        Request::Spread {
            handle,
            strong,
            start,
            end,
        } => value(study::spread(handle, &strong, start, end)?),
        Request::Words { verses } => value(study::words(&verses)),
        Request::StrongCounts { handle, start, end } => {
            value(study::strong_counts(handle, start, end)?)
        }
        Request::Lookup {
            handle,
            strong,
            word,
            prefix,
            limit,
        } => value(dict::lookup(handle, &strong, &word, prefix, limit)?),
        Request::ByTranslit { handle, word } => value(dict::by_translit(handle, &word)?),
        Request::HelloaoUsfm => value(helloao::convert(data)?),
        Request::Bdb { sizes } => match &split(data, &sizes)?[..] {
            [index, text] => value(lexicon::bdb(index, text)?),
            _ => Err("bible: the lexicon is two files".into()),
        },
        Request::StepLexicon { meanings } => {
            value(lexicon::step(&String::from_utf8_lossy(data), meanings))
        }
        Request::ModuleWrite { path } => {
            let part = serde_json::from_slice(data).map_err(|e| format!("bible: {e}"))?;
            write::write(&path, &part)?;
            value(())
        }
        Request::SwordConf => value(sword::parse_conf(&String::from_utf8_lossy(data))?),
        Request::SwordLicence { conf } => value(catalogue::sword_licence(&conf)),
        Request::SwordSupported { conf } => value(sword::supported(&conf).err()),
        Request::Catalogue { source } => value(catalogue::parse(&source, data)?),
        Request::MasterList => value(catalogue::master_list(&String::from_utf8_lossy(data))),
        Request::Duplicates { items, order } => value(catalogue::duplicates(&items, &order)),
        Request::Language { code, name } => value(language::describe(&code, &name)),
        Request::CcFromPage => value(catalogue::cc_from_page(&String::from_utf8_lossy(data))),
        Request::Excerpts { entry, keep } => value(fathers::label(&entry, keep.as_deref())),
        Request::Translators => value(fathers::translators(data)?),
        Request::LeafConvert { files } => value(leaf::convert(&files)?),
        Request::GospelParallels { start, end } => value(gospels::parallels(start, end)),
        Request::Speakers { q, start, end } => value(speakers::list(&q, start, end)),
        Request::Speaker { name } => value(speakers::lookup(&name)?),
        Request::SpeakerSays { name, spans } => value(speakers::says(&name, &spans)),
        Request::Install { from, options } => value(install::install(*options, from.read(data)?)?),
        Request::Definitions {
            source_type,
            entries,
        } => value(entries::definitions(&source_type, &entries)),
        Request::SwordCheck(m) => value(sword::check(&m)?),
        Request::SwordWalk(m) => value(sword::walk(&m)?),
        Request::SwordDict(m) => value(sword::walk_dict(&m)?),
        Request::SwordEnglishMap { versification } => value(sword::english_map(&versification)?),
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
