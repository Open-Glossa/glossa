//! What cites: the citation as it is written in a document (markdown.rs), SBL passages (sbl.rs),
//! the CSL-JSON of a library book or a typed entry (sources.rs), and a document's citations and
//! bibliography (render.rs). internal/cite finds the sources, which are still in Go's library,
//! Bibles and plugins, and calls this through gc_csl.
mod markdown;
mod render;
mod sbl;
mod sources;

use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
#[serde(tag = "do", rename_all = "snake_case")]
pub enum Request {
    /// A citation at the start of text, and how many bytes it took; null if there is none.
    Parse {
        text: String,
    },
    Format {
        cite: markdown::Cite,
    },
    /// The citations in a Markdown text, in order.
    Extract {
        text: String,
    },
    /// A typed reference with the SBL abbreviation; null if it is not one.
    Passage {
        text: String,
    },
    Book {
        key: String,
        book: sources::Book,
    },
    Manual {
        key: String,
        entry: sources::Manual,
    },
    Render(render::Request),
    Short(render::Request),
}

pub fn run(request: Request) -> Result<Value, String> {
    Ok(match request {
        Request::Parse { text } => match markdown::parse(&text) {
            Some((cite, len)) => json!({"cite": cite, "len": len}),
            None => Value::Null,
        },
        Request::Format { cite } => json!(markdown::format(&cite)),
        Request::Extract { text } => json!(markdown::extract(&text)),
        Request::Passage { text } => json!(sbl::passage(&text)),
        Request::Book { key, book } => book.csl(&key),
        Request::Manual { key, entry } => entry.csl(&key),
        Request::Render(r) => r.render()?,
        Request::Short(r) => r.short()?,
    })
}
