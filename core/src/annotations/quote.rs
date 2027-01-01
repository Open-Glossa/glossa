//! Finding quoted words again. Positions are indexes in characters into a document's paragraphs
//! joined by a newline, or (paragraph, UTF-16 unit) pairs as the reader counts them.

/// How much text a TextQuoteSelector carries on each side of the words (ADR 0018).
pub const CONTEXT_CHARS: usize = 32;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Quote {
    pub prefix: String,
    pub exact: String,
    pub suffix: String,
}

#[derive(Debug, PartialEq)]
pub enum Found {
    No,
    /// More than one place, and the text around them does not say which.
    Ambiguous,
    /// The place at this index.
    At(usize),
}

/// A place a quote's words occur, [a, b), and how many characters around it agree.
#[derive(Debug)]
pub struct Hit {
    pub a: usize,
    pub b: usize,
    pub score: usize,
}

pub struct Doc {
    chars: Vec<char>,
    /// Where each paragraph starts in chars, and how long it is.
    paras: Vec<(usize, usize)>,
}

/// Text with every run of whitespace as one space, and where each kept character came from.
fn normalise(text: impl Iterator<Item = char>) -> (Vec<char>, Vec<usize>) {
    let (mut out, mut from) = (Vec::new(), Vec::new());
    let mut space = true;
    for (i, c) in text.enumerate() {
        let white = c.is_whitespace();
        if !(white && space) {
            out.push(if white { ' ' } else { c });
            from.push(i);
        }
        space = white;
    }
    while out.last() == Some(&' ') {
        out.pop();
        from.pop();
    }
    (out, from)
}

/// Runs of whitespace as one space, keeping those at the ends, which matter at the edge of a
/// prefix or a suffix.
pub fn collapse_space(s: &str) -> Vec<char> {
    let mut out: Vec<char> = Vec::new();
    for c in s.chars() {
        if !c.is_whitespace() {
            out.push(c);
        } else if out.last() != Some(&' ') {
            out.push(' ');
        }
    }
    out
}

/// Text with its whitespace collapsed and trimmed, for comparing two pieces of it.
pub fn squash(s: &str) -> String {
    normalise(s.chars()).0.into_iter().collect()
}

/// The best of several places by their scores: one needs no context, and with more, one must be
/// clearly better than the rest.
pub fn choose(scores: &[usize]) -> Found {
    match scores {
        [] => Found::No,
        [_] => Found::At(0),
        _ => {
            let best = scores.iter().copied().max().unwrap_or(0);
            let mut at = (0..scores.len()).filter(|i| scores[*i] == best);
            match (at.next(), at.next()) {
                (Some(i), None) if best > 0 => Found::At(i),
                _ => Found::Ambiguous,
            }
        }
    }
}

impl Doc {
    pub fn new<S: AsRef<str>>(paras: &[S]) -> Self {
        let mut d = Doc {
            chars: Vec::new(),
            paras: Vec::new(),
        };
        for (i, p) in paras.iter().enumerate() {
            if i > 0 {
                d.chars.push('\n');
            }
            let start = d.chars.len();
            d.chars.extend(p.as_ref().chars());
            d.paras.push((start, d.chars.len() - start));
        }
        d
    }

    /// The length in characters.
    pub fn len(&self) -> usize {
        self.chars.len()
    }

    pub fn at(&self, i: usize) -> Option<char> {
        self.chars.get(i).copied()
    }

    /// The character index of a paragraph (0-based) and a UTF-16 offset into it.
    pub fn index(&self, para: i64, off: i64) -> Option<usize> {
        let (start, len) = *self.paras.get(usize::try_from(para).ok()?)?;
        let off = usize::try_from(off).ok()?;
        let (mut units, mut i) = (0, 0);
        while i < len && units < off {
            units += self.chars[start + i].len_utf16();
            i += 1;
        }
        (units >= off).then_some(start + i)
    }

    /// The paragraph (0-based) and UTF-16 offset of a character index.
    pub fn pos(&self, idx: usize) -> (usize, usize) {
        let Some(p) = self.paras.iter().rposition(|(start, _)| idx >= *start) else {
            return (0, 0);
        };
        let (start, len) = self.paras[p];
        let end = (idx - start).min(len);
        let units = self.chars[start..start + end].iter().map(|c| c.len_utf16());
        (p, units.sum())
    }

    pub fn slice(&self, a: usize, b: usize) -> String {
        let b = b.min(self.chars.len());
        if a >= b {
            return String::new();
        }
        self.chars[a..b].iter().collect()
    }

    /// The quote for the words from a up to b.
    pub fn quote_at(&self, a: usize, b: usize) -> Quote {
        let b = b.min(self.chars.len());
        Quote {
            prefix: self.slice(a.saturating_sub(CONTEXT_CHARS), a),
            exact: self.slice(a, b),
            suffix: self.slice(b, b + CONTEXT_CHARS),
        }
    }

    /// Every place the quote's words occur. Spaces and line breaks are not told apart.
    pub fn find_all(&self, q: &Quote) -> Vec<Hit> {
        let want = normalise(q.exact.chars()).0;
        if want.is_empty() {
            return Vec::new();
        }
        let (hay, from) = normalise(self.chars.iter().copied());
        let (pre, suf) = (collapse_space(&q.prefix), collapse_space(&q.suffix));
        let mut out = Vec::new();
        for (i, w) in hay.windows(want.len()).enumerate() {
            if w != want {
                continue;
            }
            let before = hay[..i].iter().rev().zip(pre.iter().rev());
            let after = hay[i + want.len()..].iter().zip(&suf);
            out.push(Hit {
                a: from[i],
                b: from[i + want.len() - 1] + 1,
                score: before.take_while(|(x, y)| x == y).count()
                    + after.take_while(|(x, y)| x == y).count(),
            });
        }
        out
    }
}
