//! What cites: the citation as it is written in a document (markdown.rs), SBL passages (sbl.rs),
//! the CSL-JSON of a library book or a typed entry (sources.rs), and a document's citations and
//! bibliography (render.rs). internal/cite calls this through gc_csl; finding the sources is in
//! core/src/commands/cite.
mod markdown;
mod render;
mod sbl;
mod sources;

pub(crate) use sources::{Book, Manual};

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
        Request::Render(r) => r.render()?,
        Request::Short(r) => r.short()?,
    })
}
