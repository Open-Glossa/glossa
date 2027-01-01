//! A narrated EPUB's timings: which element of the text is read at which time of which recording.

use super::epub::resolve;
use super::sanitize::book_id;
use quick_xml::events::{BytesStart, Event};
use serde::Serialize;
use std::collections::HashMap;

const MAX_CLIPS: usize = 20_000;

#[derive(Serialize)]
pub struct Clip {
    id: String,
    audio: String,
    begin: f64,
    #[serde(skip_serializing_if = "is_zero")]
    end: f64,
}

fn is_zero(n: &f64) -> bool {
    *n == 0.0
}

fn attribute(e: &BytesStart, name: &str) -> String {
    e.attributes()
        .flatten()
        .find(|a| a.key.local_name().as_ref() == name.as_bytes())
        .and_then(|a| a.unescape_value().ok())
        .map_or_else(String::new, |v| v.into_owned())
}

/// A SMIL document's <par>s that read the chapter at page. <seq>s only group them, so document
/// order is reading order. A clip with no element, no recording in the book or an unreadable time
/// is left out.
pub fn clips(
    recordings: &HashMap<String, String>,
    smil: &[u8],
    base: &str,
    page: &str,
) -> Vec<Clip> {
    let mut reader = quick_xml::Reader::from_reader(smil);
    reader.config_mut().expand_empty_elements = true;
    let mut out = Vec::new();
    let (mut text, mut audio, mut begin, mut end) =
        (String::new(), String::new(), String::new(), String::new());
    let mut buffer = Vec::new();
    while out.len() < MAX_CLIPS {
        match reader.read_event_into(&mut buffer) {
            Ok(Event::Start(e)) => match e.local_name().as_ref() {
                b"par" => {
                    text.clear();
                    audio.clear();
                    begin.clear();
                    end.clear();
                }
                b"text" => text = attribute(&e, "src"),
                b"audio" => {
                    audio = attribute(&e, "src");
                    begin = attribute(&e, "clipBegin");
                    end = attribute(&e, "clipEnd");
                }
                _ => {}
            },
            Ok(Event::End(e)) if e.local_name().as_ref() == b"par" => {
                let id = text.split_once('#').map_or("", |x| x.1);
                let file = resolve(base, &audio);
                let (Some(from), Some(to)) = (clock(&begin), clock(&end)) else {
                    continue;
                };
                let here = resolve(base, &text).to_lowercase() == page.to_lowercase();
                if id.is_empty()
                    || audio.is_empty()
                    || !here
                    || !recordings.contains_key(&file.to_lowercase())
                {
                    continue;
                }
                out.push(Clip {
                    id: book_id(id),
                    audio: file,
                    begin: from,
                    end: to,
                });
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
        buffer.clear();
    }
    out
}

/// A SMIL clock value in seconds: "1:02:03.5", "02:03", "12.5s", "3min", "1h", "200ms" or "12".
fn clock(value: &str) -> Option<f64> {
    let mut value = value.trim();
    if value.is_empty() {
        return Some(0.0);
    }
    let mut unit = 1.0;
    for (suffix, seconds) in [("ms", 0.001), ("min", 60.0), ("h", 3600.0), ("s", 1.0)] {
        if let Some(rest) = value.strip_suffix(suffix) {
            (value, unit) = (rest, seconds);
            break;
        }
    }
    let mut total = 0.0;
    for part in value.split(':') {
        let n: f64 = part.parse().ok().filter(|n: &f64| *n >= 0.0)?;
        total = total * 60.0 + n;
    }
    Some(total * unit)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Timings come out in reading order, naming the elements as the chapter's HTML does; clips
    /// that read another document, name no recording of the book or have a bad time are left out.
    #[test]
    fn reads_clips() {
        let recordings = HashMap::from([("o/a/c.mp3".to_string(), "audio/mpeg".to_string())]);
        let smil = br#"<smil xmlns="http://www.w3.org/ns/SMIL"><body><seq>
<par><text src="../t/c.xhtml#s1"/><audio src="../a/c.mp3" clipBegin="0s" clipEnd="0:00:02.5"/></par>
<par><text src="../t/c.xhtml#s 2"/><audio src="../a/c.mp3" clipBegin="2500ms"/></par>
<par><text src="../t/other.xhtml#s3"/><audio src="../a/c.mp3"/></par>
<par><text src="../t/c.xhtml#s4"/><audio src="http://example.com/x.mp3"/></par>
<par><text src="../t/c.xhtml#s5"/><audio src="../a/c.mp3" clipBegin="soon"/></par>
</seq></body></smil>"#;
        let got = clips(&recordings, smil, "O/m/c.smil", "O/t/c.xhtml");
        let got: Vec<_> = got
            .iter()
            .map(|c| (c.id.as_str(), c.audio.as_str(), c.begin, c.end))
            .collect();
        assert_eq!(
            got,
            [
                ("bk-s1", "O/a/c.mp3", 0.0, 2.5),
                ("bk-s_2", "O/a/c.mp3", 2.5, 0.0)
            ]
        );
    }
}
