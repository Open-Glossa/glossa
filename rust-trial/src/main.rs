//! Trial of OpenGlossa's library and search in Rust. Not for release.
mod books;
mod extract;
mod fuzzy;
mod library;
mod migrations;
mod refs;
mod search;
mod serve;
mod store;
mod util;
mod verse;

use serde_json::{Value, json};
use std::sync::Arc;
use util::*;

pub struct Core { pub store: Arc<store::Store>, pub search: Arc<search::Search> }

impl Core {
    pub fn open(data: &str) -> Res<Core> {
        let data = std::path::Path::new(data);
        Ok(Core { store: Arc::new(store::Store::open(data)?), search: Arc::new(search::Search::new(data)) })
    }

    /// The ported commands, with the same names, parameters and results as the Go registry.
    /// None means the trial has not ported it.
    pub fn run(&self, id: &str, p: &Value) -> Option<Res<Value>> {
        let s = &self.store;
        Some(match id {
            "library.add" => {
                let paths: Vec<String> = serde_json::from_value(p["paths"].clone()).unwrap_or_default();
                library::add(s, &paths)
            }
            "library.folders" => library::folders(s).map(|f| json!(f)),
            // Other filters (type, licence, collection and so on) are not ported, so those go to the Go core.
            "library.items" if p.as_object().is_none_or(|o| o.keys().all(|k| ["text", "kind", "added_since", "limit", "offset"].contains(&k.as_str()))) => library::items(s, p),
            "search.index" => self.search.start(s, p["folder_id"].as_str(), p["wait"].as_bool().unwrap_or(false)),
            "search.status" => self.search.status(s),
            "search.query" => self.search.query(s, p, false),
            "search.refs" => self.search.query(s, p, true),
            _ => return None,
        })
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let res = match args.get(1).map(String::as_str) {
        // run <data> <command> <json>...: runs commands in one process, printing "id ms result".
        Some("run") if args.len() > 2 => Core::open(&args[2]).map(|core| {
            for pair in args[3..].chunks(2) {
                let p: Value = serde_json::from_str(pair.get(1).map_or("{}", |s| s)).unwrap_or(json!({}));
                let start = std::time::Instant::now();
                let out = match core.run(&pair[0], &p) { Some(Ok(v)) => v, Some(Err(e)) => json!({"error": e.message}), None => json!({"error": "not ported"}) };
                println!("{}\t{:.3}\t{out}", pair[0], start.elapsed().as_secs_f64() * 1000.0);
            }
            let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
            if let Some(l) = status.lines().find(|l| l.starts_with("VmHWM")) { println!("peak\t{}", l.split_whitespace().nth(1).unwrap_or("")) }
        }),
        // serve <data> <screens dir> <address> <Go core address>
        Some("serve") if args.len() == 6 => Core::open(&args[2]).and_then(|c| serve::serve(c, &args[3], &args[4], &args[5])),
        _ => Err(Error::new("bad_params", "usage: glossa-rust run <data> <command> <json>... | serve <data> <dist> <addr> <go addr>")),
    };
    if let Err(e) = res { eprintln!("{}", e.message); std::process::exit(1) }
}
