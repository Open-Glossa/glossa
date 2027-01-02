//! Search by meaning's work (crate::meaning). The app registers meaning.* and search.meaning, and
//! calls these.

use super::tx::string;
use super::{Res, Tx, params};
use crate::meaning::{self, Models};
use serde::Deserialize;
use serde_json::{Value as Json, json};

#[derive(Deserialize)]
struct Verses {
    models: Models,
    modules_dir: String,
    module: String,
    q: String,
    top: usize,
}

#[derive(Deserialize)]
struct Notes {
    models: Models,
    q: String,
}

#[derive(Deserialize)]
struct Recheck {
    models: Models,
    q: String,
    texts: Vec<String>,
}

#[derive(Deserialize)]
struct Forget {
    dir: String,
}

pub fn run(tx: &mut Tx, name: &str, p: Json) -> Res {
    match name {
        "meaning.similar_verses" => {
            let p: Verses = params(p)?;
            let hits = meaning::similar_verses(&p.models, &p.modules_dir, &p.module, &p.q, p.top)?;
            Ok(json!(hits))
        }
        "meaning.similar_notes" => {
            let p: Notes = params(p)?;
            let notes = tx
                .query(
                    "SELECT id, COALESCE(title, '') AS title, body_md FROM notes
                     WHERE deleted_at IS NULL",
                    &[],
                )?
                .iter()
                .map(|r| (string(r, "id"), string(r, "title"), string(r, "body_md")))
                .collect();
            Ok(json!(meaning::similar_notes(&p.models, &p.q, notes)?))
        }
        "meaning.recheck" => {
            let p: Recheck = params(p)?;
            Ok(json!(meaning::recheck(&p.models, &p.q, &p.texts)?))
        }
        "meaning.forget" => {
            let p: Forget = params(p)?;
            meaning::forget(&p.dir);
            Ok(Json::Null)
        }
        _ => Err(format!("core: no command {name}").into()),
    }
}
