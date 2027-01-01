//! EPUB CFIs, the part inside a chapter. An even step is the Nth element child (/4 is the second),
//! an odd step the text between elements, ":N" an offset in UTF-16 units, and "P,S,E" a range.

#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    pub n: usize,
    /// An [assertion]; not needed to follow the path.
    pub id: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Point {
    pub steps: Vec<Step>,
    pub offset: usize,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct CfiRange {
    /// The chapter's place in the reading order (1-based) when the CFI names it, else 0.
    pub spine: usize,
    pub start: Point,
    pub end: Point,
}

/// An EPUBCFISelector's value, or the older "epubcfi(/6/4!/4,/2/1:1,/3:4)".
pub fn parse_cfi(value: &str) -> Result<CfiRange, String> {
    let mut v = value.trim();
    let mut r = CfiRange::default();
    if let Some(rest) = v.strip_prefix("epubcfi(") {
        v = rest.strip_suffix(')').unwrap_or(rest);
    }
    if let Some(i) = v.rfind('!') {
        let head = &v[..i];
        let spine = steps(head.strip_suffix(',').unwrap_or(head))?.steps;
        if let [first, .., last] = &spine[..] {
            if first.n == 6 && last.n % 2 == 0 {
                r.spine = last.n / 2;
            }
        }
        v = &v[i + 1..];
    }
    match split_top(v)[..] {
        [one] => {
            r.start = steps(one)?;
            r.end = r.start.clone();
        }
        [parent, start, end] => {
            let parent = steps(parent)?;
            let join = |rest: &str| -> Result<Point, String> {
                let p = steps(rest)?;
                let mut offset = p.offset;
                if p.steps.is_empty() && parent.offset > 0 && offset == 0 {
                    offset = parent.offset;
                }
                let mut all = parent.steps.clone();
                all.extend(p.steps);
                Ok(Point { steps: all, offset })
            };
            r.start = join(start)?;
            r.end = join(end)?;
        }
        _ => return Err("a CFI is a path or a range of three parts".into()),
    }
    if r.start.steps.is_empty() || r.end.steps.is_empty() {
        return Err("the CFI has no steps".into());
    }
    Ok(r)
}

/// Splits on commas that are not inside [...] and not escaped with ^.
fn split_top(s: &str) -> Vec<&str> {
    let b = s.as_bytes();
    let (mut out, mut depth, mut from, mut i) = (Vec::new(), 0usize, 0, 0);
    while i < b.len() {
        match b[i] {
            b'^' => i += 1,
            b'[' => depth += 1,
            b']' => depth = depth.saturating_sub(1),
            b',' if depth == 0 => {
                out.push(&s[from..i]);
                from = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    out.push(&s[from..]);
    out
}

fn number(s: &str, from: usize) -> (Option<usize>, usize) {
    let b = s.as_bytes();
    let mut j = from;
    while j < b.len() && b[j].is_ascii_digit() {
        j += 1;
    }
    (s[from..j].parse().ok(), j)
}

fn steps(s: &str) -> Result<Point, String> {
    let b = s.as_bytes();
    let mut p = Point::default();
    let mut i = 0;
    while i < b.len() {
        let bad = |what: &str| format!("{what} in the CFI at {:?}", &s[i..]);
        match b[i] {
            b'/' => {
                let (n, mut j) = number(s, i + 1);
                let n = n.filter(|n| *n >= 1).ok_or_else(|| bad("bad step"))?;
                let mut id = String::new();
                if b.get(j) == Some(&b'[') {
                    (j, id) = assertion(b, j);
                }
                p.steps.push(Step { n, id });
                i = j;
            }
            b':' => {
                let (n, j) = number(s, i + 1);
                p.offset = n.ok_or_else(|| bad("bad offset"))?;
                i = j;
                if b.get(i) == Some(&b'[') {
                    i = assertion(b, i).0;
                }
            }
            _ => return Err(bad("no step")),
        }
    }
    Ok(p)
}

/// Reads "[...]" from b[at]: where it ends and what it holds.
fn assertion(b: &[u8], at: usize) -> (usize, String) {
    let mut text = Vec::new();
    let mut i = at + 1;
    while i < b.len() {
        match b[i] {
            b'^' => {
                i += 1;
                text.extend(b.get(i));
            }
            b']' => return (i + 1, String::from_utf8_lossy(&text).into_owned()),
            c => text.push(c),
        }
        i += 1;
    }
    (b.len(), String::from_utf8_lossy(&text).into_owned())
}

fn written(steps: &[Step]) -> String {
    let mut out = String::new();
    for s in steps {
        out.push_str(&format!("/{}", s.n));
        if !s.id.is_empty() {
            out.push('[');
            for c in s.id.chars() {
                if "^[],();=".contains(c) {
                    out.push('^');
                }
                out.push(c);
            }
            out.push(']');
        }
    }
    out
}

impl CfiRange {
    /// The range as an EPUBCFISelector's value, without the chapter: "P,S,E".
    pub fn value(&self) -> String {
        let (a, b) = (&self.start, &self.end);
        let shared = a
            .steps
            .iter()
            .zip(&b.steps)
            .take_while(|(x, y)| x.n == y.n)
            .count();
        let rest = |p: &Point, k: usize| format!("{}:{}", written(&p.steps[k..]), p.offset);
        if shared == 0 {
            return format!("{},{}", rest(a, 0), rest(b, 0));
        }
        format!(
            "{},{},{}",
            written(&a.steps[..shared]),
            rest(a, shared),
            rest(b, shared)
        )
    }
}
