//! The C interface for internal/csl: one call, a JSON request and a JSON reply, {"ok": ...} or
//! {"err": "..."}, freed with gc_free. The last few styles and
//! locale files read are kept, since a document render sends the same ones several times.
use super::item::{Item, parse_item};
use super::locale::{Locale, Locales};
use super::processor::{Cluster, Processor};
use super::style::Style;
use serde::Deserialize;
use serde_json::{Value, json};
use std::ffi::{CStr, CString, c_char};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Mutex};

/// Files recently parsed, newest last, found again by their whole text.
struct Cache<T>(Mutex<Vec<(String, Arc<T>)>>);

impl<T> Cache<T> {
    const fn new() -> Self {
        Cache(Mutex::new(Vec::new()))
    }

    fn get(&self, src: &str, parse: fn(&str) -> Result<T, String>) -> Result<Arc<T>, String> {
        let mut kept = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, v)) = kept.iter().find(|(s, _)| s == src) {
            return Ok(v.clone());
        }
        let v = Arc::new(parse(src)?);
        if kept.len() >= 8 {
            kept.remove(0);
        }
        kept.push((src.to_string(), v.clone()));
        Ok(v)
    }
}

static STYLES: Cache<Style> = Cache::new();
static LOCALES: Cache<Locale> = Cache::new();

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
enum Request {
    /// A style's metadata, or why it cannot be used.
    Style {
        xml: String,
    },
    Locale {
        xml: String,
    },
    /// A bundled style or locale file's text, or null.
    BundledFile {
        name: String,
    },
    /// The style of that id, bundled or in dir, or null.
    FindStyle {
        dir: String,
        id: String,
    },
    /// Every style that can be used.
    Styles {
        dir: String,
    },
    Item {
        item: Value,
    },
    Citations(Document),
    Bibliography(Document),
    /// What internal/cite asks for (super::cite).
    Cite {
        cite: Box<super::cite::Request>,
    },
}

/// Everything a processor is made from.
#[derive(Deserialize)]
#[serde(default)]
#[derive(Default)]
pub(super) struct Document {
    style: String,
    /// The independent style a dependent one follows.
    parent: Option<String>,
    locales: Vec<String>,
    lang: String,
    no_positions: bool,
    pub(super) items: Vec<Item>,
    register: Option<Vec<String>>,
    clusters: Option<Vec<Cluster>>,
    /// Limit the bibliography to these items.
    only: Option<Vec<String>>,
}

impl Document {
    pub(super) fn processor(self) -> Result<(Processor, Option<Vec<String>>), String> {
        let mut style = STYLES.get(&self.style, Style::load)?;
        if let Some(parent) = &self.parent {
            let parent = STYLES.get(parent, Style::load)?;
            style = Arc::new(Style::clone(&style).with_parent(Style::clone(&parent)));
        }
        let mut locales = Locales::default();
        for l in &self.locales {
            locales.add(LOCALES.get(l, Locale::load)?);
        }
        let mut p = Processor::new(style, &locales, self.items, &self.lang, self.no_positions)?;
        p.register(self.register.unwrap_or_default());
        for c in self.clusters.unwrap_or_default() {
            p.add_cluster(c)?;
        }
        Ok((p, self.only))
    }
}

fn run(request: &str) -> Result<Value, String> {
    let request: Request = serde_json::from_str(request).map_err(|e| format!("csl: {e}"))?;
    let value = |v: Result<Value, serde_json::Error>| v.map_err(|e| format!("csl: {e}"));
    match request {
        Request::Style { xml } => {
            let s = Style::load(&xml)?;
            Ok(json!({
                "ID": s.id,
                "Title": s.title,
                "Class": s.class,
                "Version": s.version,
                "Dependent": s.dependent,
                "ParentLink": s.parent_link,
                "DefaultLocale": s.opt("default-locale"),
                "HasBibliography": s.has_bibliography(),
            }))
        }
        Request::Locale { xml } => Ok(json!({"Lang": Locale::load(&xml)?.lang})),
        Request::Cite { cite } => super::cite::run(*cite),
        Request::BundledFile { name } => Ok(json!(super::library::bundled_file(&name))),
        Request::Styles { dir } => Ok(super::library::list(&dir)),
        Request::FindStyle { dir, id } => {
            Ok(super::library::find(&dir, &id).map_or(Value::Null, |s| {
                json!({
                    "ID": id,
                    "Title": s.title,
                    "Class": s.class,
                    "Version": s.version,
                    "DefaultLocale": s.default_locale,
                    "HasBibliography": s.has_bibliography,
                    "XML": s.xml,
                    "Parent": s.parent,
                })
            }))
        }
        Request::Item { item } => value(serde_json::to_value(parse_item(&item)?)),
        Request::Citations(d) => value(serde_json::to_value(d.processor()?.0.citations())),
        Request::Bibliography(d) => {
            let (mut p, only) = d.processor()?;
            let only = only.map(|o| o.into_iter().collect());
            value(serde_json::to_value(p.bibliography(only.as_ref())))
        }
    }
}

fn answer(request: &str) -> String {
    match catch_unwind(AssertUnwindSafe(|| run(request))) {
        Ok(Ok(v)) => json!({"ok": v}),
        Ok(Err(e)) => json!({"err": e}),
        Err(_) => json!({"err": "csl: the citation formatter stopped unexpectedly"}),
    }
    .to_string()
}

/// # Safety
/// request is a C string that outlives the call. The reply is freed with gc_free.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gc_csl(request: *const c_char) -> *mut c_char {
    let text = if request.is_null() {
        ""
    } else {
        // SAFETY: Go passes a NUL-terminated string that outlives the call.
        unsafe { CStr::from_ptr(request) }.to_str().unwrap_or("")
    };
    // JSON escapes NUL, so this cannot fail.
    CString::new(answer(text)).unwrap_or_default().into_raw()
}
