use super::eval::Renderer;
use super::item::Date;
use super::rich::{Rich, all_empty, leaf};
use super::text::{ordinal_suffix, two_digits};
use super::xml::Node;
use std::borrow::Cow;

/// One date-part of a date format, with the attributes that apply to it.
struct DatePart<'a> {
    name: String,
    el: Cow<'a, Node>,
}

pub fn sort_date(d: &Date) -> String {
    let enc = |y: i64, m: i64, dd: i64| format!("{:07}{m:02}{dd:02}", y.saturating_add(100_000));
    let mut s = enc(d.y, d.m, d.d);
    if d.has_end {
        s.push('-');
        s.push_str(&enc(d.end_y, d.end_m, d.end_d));
    }
    s
}

impl<'a> Renderer<'a> {
    pub fn date(&mut self, n: &Node) -> Vec<Rich> {
        let v = n.a("variable");
        self.called += 1;
        let item = self.item;
        let Some(d) = item.dates.get(v).filter(|d| !d.is_empty()) else {
            return Vec::new();
        };
        if self.suppressed.contains(v) {
            return Vec::new();
        }
        self.note(v);
        if self.sort_mode {
            self.non_empty += 1;
            return vec![leaf(sort_date(d))];
        }
        if !d.literal.is_empty() && d.y == 0 {
            self.non_empty += 1;
            return self.wrap(n, vec![leaf(&d.literal)]);
        }
        let parts = self.date_parts(n);
        let mut suffix = String::new();
        if v == "issued" && !self.p.style.uses_suffix && !self.suffix_done {
            suffix = self.dis.year_suffix.clone();
            self.suffix_done = !suffix.is_empty();
        }
        let mut delim = n.a("delimiter").to_string();
        if delim.is_empty() && n.has("form") {
            delim = self
                .p
                .loc
                .dates
                .get(n.a("form"))
                .map_or("", |f| f.a("delimiter"))
                .to_string();
        }
        let body = self.format_date(d, &parts, &delim, &suffix);
        let out = self.wrap(n, body);
        if !all_empty(&out) {
            self.non_empty += 1;
        }
        out
    }

    /// The parts to render, from the style or the locale's date format.
    fn date_parts<'n>(&self, n: &'n Node) -> Vec<DatePart<'n>>
    where
        'a: 'n,
    {
        let dp = n.a("date-parts");
        let want = |name: &str| {
            if dp.is_empty() {
                matches!(name, "year" | "month" | "day")
            } else {
                dp.split('-').any(|p| p == name)
            }
        };
        let mut out = Vec::new();
        let form = n.a("form");
        if form.is_empty() {
            for p in n.children("date-part").filter(|p| want(p.a("name"))) {
                out.push(DatePart {
                    name: p.a("name").into(),
                    el: Cow::Borrowed(p),
                });
            }
            return out;
        }
        let loc: &'a _ = &self.p.loc;
        let Some(format) = loc.dates.get(form) else {
            return out;
        };
        for p in format.children("date-part") {
            let name = p.a("name");
            if !want(name) {
                continue;
            }
            let own = n
                .children("date-part")
                .filter(|o| o.a("name") == name)
                .last();
            let el = match own {
                Some(o) => {
                    let mut merged = Node {
                        name: "date-part".into(),
                        attr: p.attr.clone(),
                        ..Node::default()
                    };
                    for (k, v) in &o.attr {
                        if k != "form" {
                            merged.attr.insert(k.clone(), v.clone());
                        }
                    }
                    Cow::Owned(merged)
                }
                None => Cow::Borrowed(p),
            };
            out.push(DatePart {
                name: name.into(),
                el,
            });
        }
        out
    }

    fn part_value(&self, p: &DatePart, y: i64, m: i64, d: i64, season: i64) -> String {
        let form = p.el.a("form");
        match p.name.as_str() {
            "year" if y != 0 => self.year_text(y, form),
            "month" => {
                if m == 0 {
                    if season > 0 {
                        return self.term(&format!("season-{}", two_digits(season)), "long", false);
                    }
                    return String::new();
                }
                let term = format!("month-{}", two_digits(m));
                match form {
                    "numeric" => m.to_string(),
                    "numeric-leading-zeros" => two_digits(m),
                    "short" => self.term(&term, "short", false),
                    _ => self.term(&term, "long", false),
                }
            }
            "day" if d != 0 => match form {
                "numeric-leading-zeros" => two_digits(d),
                "ordinal" => {
                    let loc = &self.p.loc;
                    if loc.option("limit-day-ordinals-to-day-1") == "true" && d != 1 {
                        return d.to_string();
                    }
                    format!("{d}{}", ordinal_suffix(loc, d, loc.gender_of("day")))
                }
                _ => d.to_string(),
            },
            _ => String::new(),
        }
    }

    fn year_text(&self, y: i64, form: &str) -> String {
        if y < 0 {
            format!("{} {}", y.unsigned_abs(), self.term("bc", "long", false))
        } else if y < 1000 && y > 0 {
            if form == "short" {
                format!("{:02}", y % 100)
            } else {
                format!("{y} {}", self.term("ad", "long", false))
            }
        } else if form == "short" {
            format!("{:02}", y % 100)
        } else {
            y.to_string()
        }
    }

    /// Renders the parts with the date values, one unit per part. drop_last_suffix removes the
    /// suffix of the final part (used for the start of a range).
    #[allow(clippy::too_many_arguments)]
    fn render_parts(
        &self,
        parts: &[DatePart],
        (y, m, d, season): (i64, i64, i64, i64),
        year_suffix: &str,
        drop_last_suffix: bool,
    ) -> Vec<Vec<Rich>> {
        let vals: Vec<String> = parts
            .iter()
            .map(|p| self.part_value(p, y, m, d, season))
            .collect();
        let last = vals.iter().rposition(|v| !v.is_empty());
        let mut out = Vec::new();
        for (i, (p, mut val)) in parts.iter().zip(vals).enumerate() {
            if val.is_empty() {
                continue;
            }
            if p.name == "year" {
                val.push_str(year_suffix);
            }
            let mut el = Cow::Borrowed(p.el.as_ref());
            if drop_last_suffix && Some(i) == last && !el.a("suffix").is_empty() {
                el.to_mut().attr.remove("suffix");
            }
            out.push(self.wrap(&el, vec![leaf(val)]));
        }
        out
    }

    fn format_date(&self, d: &Date, parts: &[DatePart], delim: &str, suffix: &str) -> Vec<Rich> {
        let begin = (d.y, d.m, d.d, d.season);
        let finish = (d.end_y, d.end_m, d.end_d, d.end_season);
        let whole = || super::eval::join(self.render_parts(parts, begin, suffix, false), delim);
        if !d.has_end {
            return whole();
        }
        if d.end_y == 0 {
            let mut out = whole();
            out.push(leaf(range_delim(parts, true, true)));
            return out;
        }
        let diff_y = d.y != d.end_y;
        let diff_m = diff_y || d.m != d.end_m || d.season != d.end_season;
        let diff_d = diff_m || d.d != d.end_d;
        if !diff_d {
            return whole();
        }
        let differs = |p: &DatePart| match p.name.as_str() {
            "year" => diff_y,
            "month" => diff_m,
            _ => diff_d,
        };
        let (Some(first), Some(last)) = (
            parts.iter().position(differs),
            parts.iter().rposition(differs),
        ) else {
            return whole();
        };
        let rd = range_delim(parts, diff_y, diff_m);
        let start_suffix = if diff_y { suffix } else { "" };
        let mut lead = self.render_parts(&parts[..first], begin, suffix, false);
        lead.extend(self.render_parts(&parts[first..=last], begin, start_suffix, true));
        let mut end = self.render_parts(&parts[first..=last], finish, suffix, false);
        end.extend(self.render_parts(&parts[last + 1..], finish, suffix, false));
        let mut out = super::eval::join(lead, delim);
        out.push(leaf(rd));
        out.extend(super::eval::join(end, delim));
        out
    }
}

fn range_delim(parts: &[DatePart], diff_y: bool, diff_m: bool) -> String {
    let name = if diff_y {
        "year"
    } else if diff_m {
        "month"
    } else {
        "day"
    };
    parts
        .iter()
        .find(|p| p.name == name && p.el.has("range-delimiter"))
        .map_or("–".to_string(), |p| p.el.a("range-delimiter").to_string())
}
