//! Curly quotes, colliding punctuation and punctuation-in-quote.
use super::chars::{is_digit, is_letter};
use super::rich::{Tok, text_tok};

/// The terms used to quote text.
pub struct Quotes {
    pub open: String,
    pub close: String,
    pub open_inner: String,
    pub close_inner: String,
}

fn is_punct(r: char) -> bool {
    ".,;:!?".contains(r)
}

/// Turns straight quotes into curly ones, collapses colliding punctuation where one piece of
/// text meets the next, and moves punctuation into closing quotes when the locale asks for it.
pub fn tidy(toks: Vec<Tok>, q: &Quotes, punct_in_quote: bool) -> Vec<Tok> {
    let mut toks = smart_quotes(toks, q);
    collide(&mut toks);
    if punct_in_quote {
        move_into_quotes(&mut toks);
        collide(&mut toks);
    }
    toks
}

/// Replaces straight quotes and apostrophes in the text with the locale's quotes, choosing outer
/// or inner by nesting. Quotes it makes count as quotes for moving punctuation.
fn smart_quotes(toks: Vec<Tok>, q: &Quotes) -> Vec<Tok> {
    // 0 for a quote the style added, otherwise the straight character
    let mut stack: Vec<u8> = Vec::new();
    let mut prev = ' ';
    let mut out = Vec::with_capacity(toks.len());
    for t in toks {
        if t.kind != b't' {
            out.push(t);
            continue;
        }
        if t.quote_open {
            stack.push(0);
        } else if t.quote_close {
            stack.pop();
        } else if t.s.contains(['"', '\'']) {
            let rs: Vec<char> = t.s.chars().collect();
            let mut b = String::new();
            for (j, &c) in rs.iter().enumerate() {
                if c != '"' && c != '\'' {
                    b.push(c);
                    prev = c;
                    continue;
                }
                let next = rs.get(j + 1).copied().unwrap_or('\0');
                let (s, open, closing) = straight_quote(c, prev, next, &mut stack, q);
                prev = s.chars().last().unwrap_or(prev);
                if (open || closing) && !t.affix {
                    if !b.is_empty() {
                        out.push(text_tok(std::mem::take(&mut b)));
                    }
                    out.push(Tok {
                        quote_open: open,
                        quote_close: closing,
                        ..text_tok(s)
                    });
                } else {
                    b.push_str(&s);
                }
            }
            if !b.is_empty() {
                out.push(text_tok(b));
            }
            continue;
        }
        if let Some(last) = t.s.chars().last() {
            prev = last;
        }
        out.push(t);
    }
    out
}

/// The text for a straight quote, and whether it opens or closes a quotation.
fn straight_quote(
    c: char,
    prev: char,
    next: char,
    stack: &mut Vec<u8>,
    q: &Quotes,
) -> (String, bool, bool) {
    let word = |r: char| is_letter(r) || is_digit(r);
    let opening = matches!(prev, ' ' | '(' | '[' | '\u{a0}' | '\n' | '“' | '‘');
    let top = stack.last().copied();
    let apostrophe = || ("’".to_string(), false, false);
    let open = |stack: &mut Vec<u8>, kind: u8| {
        let s = if stack.len().is_multiple_of(2) {
            &q.open
        } else {
            &q.open_inner
        };
        stack.push(kind);
        (s.clone(), true, false)
    };
    let close = |stack: &mut Vec<u8>| {
        stack.pop();
        let s = if stack.len().is_multiple_of(2) {
            &q.close
        } else {
            &q.close_inner
        };
        (s.clone(), false, true)
    };
    if c == '\'' {
        if word(prev) && word(next) {
            return apostrophe();
        }
        if opening && is_digit(next) {
            return apostrophe();
        }
        if top == Some(b'\'') && !opening {
            return close(stack);
        }
        if !opening {
            return apostrophe();
        }
        return open(stack, b'\'');
    }
    if top == Some(b'"') && !opening {
        return close(stack);
    }
    if opening
        || (next != '\0' && !next.is_whitespace() && !".,;:!?)]".contains(next) && !is_letter(prev))
    {
        return open(stack, b'"');
    }
    if !stack.is_empty() {
        return close(stack);
    }
    open(stack, b'"')
}

/// The punctuation rules where text meets text: a repeated mark is dropped; a colon, semicolon or
/// period after a semicolon, exclamation or question mark is dropped; and a colon or semicolon
/// before an exclamation or question mark is dropped.
fn collide(toks: &mut [Tok]) {
    let mut last = '\0';
    let mut last_idx = None;
    for i in 0..toks.len() {
        if toks[i].kind != b't' {
            continue;
        }
        while let Some(r) = toks[i].s.chars().next() {
            if r == ' ' && last == ' ' {
                toks[i].s.remove(0);
                continue;
            }
            if !is_punct(r) || !is_punct(last) {
                break;
            }
            let (drop_prev, drop_next) = collision(last, r);
            if drop_prev && let Some(li) = last_idx {
                let li: usize = li;
                toks[li].s.pop();
                last = last_rune_before(toks, li);
                continue;
            }
            if !drop_next {
                break;
            }
            toks[i].s.remove(0);
        }
        if let Some(c) = toks[i].s.chars().last() {
            last = c;
            last_idx = Some(i);
        }
    }
}

fn last_rune_before(toks: &[Tok], i: usize) -> char {
    toks[..=i]
        .iter()
        .rev()
        .filter(|t| t.kind == b't')
        .find_map(|t| t.s.chars().last())
        .unwrap_or('\0')
}

fn collision(prev: char, next: char) -> (bool, bool) {
    if prev == next {
        return (false, true);
    }
    match next {
        ':' => (false, ";!?".contains(prev)),
        '.' => (false, ":;!?".contains(prev)),
        '!' | '?' => (":;".contains(prev), false),
        _ => (false, false),
    }
}

fn move_into_quotes(toks: &mut [Tok]) {
    for i in 0..toks.len() {
        if toks[i].kind != b't' || !toks[i].quote_close {
            continue;
        }
        if prev_text_is_close(toks, i) {
            continue; // the innermost close of a run takes the punctuation
        }
        let mut j = i + 1;
        while j < toks.len()
            && (toks[j].kind != b't' || toks[j].s.is_empty() || toks[j].quote_close)
        {
            j += 1;
        }
        while j < toks.len() {
            if toks[j].kind != b't' || toks[j].s.is_empty() {
                j += 1;
                continue;
            }
            match toks[j].s.chars().next() {
                Some(r) if ".,!?".contains(r) => {
                    toks[j].s.remove(0);
                    toks[i].s.insert(0, r);
                }
                _ => break,
            }
            j += 1;
        }
    }
}

fn prev_text_is_close(toks: &[Tok], i: usize) -> bool {
    toks[..i]
        .iter()
        .rev()
        .find(|t| t.kind == b't' && !t.s.is_empty())
        .is_some_and(|t| t.quote_close)
}
