//! Which books a filter picks: library.items, collections and their counts all use it.

use super::collections::{self, Rule};
use crate::commands::Res;
use crate::commands::tx::{Tx, int, text};
use crate::store::Val;
use serde::Deserialize;
use serde_json::{Value as Json, json};

/// The filter of library.items.
#[derive(Deserialize, Default, Clone)]
#[serde(default)]
pub struct Filter {
    pub kind: String,
    pub folder_id: String,
    pub author: String,
    pub text: String,
    pub facet: String,
    pub value: String,
    pub needs_licence: bool,
    pub added_since: i64,
    pub licence_type: String,
    pub licence_kind: String,
    #[serde(rename = "type")]
    pub book_type: String,
    pub tradition: String,
    pub set_by: String,
    pub language: String,
    pub year_from: i64,
    pub year_to: i64,
    pub collection_id: String,
    pub limit: i64,
    pub offset: i64,
    /// Set by built-in groupings: a credited person's whole name.
    #[serde(skip)]
    pub author_exact: String,
    /// Set by the Author grouping: has a credited person.
    #[serde(skip)]
    pub author_any: bool,
}

impl From<&Rule> for Filter {
    fn from(r: &Rule) -> Filter {
        Filter {
            book_type: r.book_type.clone(),
            tradition: r.tradition.clone(),
            author: r.author.clone(),
            text: r.text.clone(),
            language: r.language.clone(),
            year_from: r.year_from,
            year_to: r.year_to,
            folder_id: r.folder_id.clone(),
            licence_type: r.licence.clone(),
            licence_kind: r.licence_kind.clone(),
            ..Filter::default()
        }
    }
}

/// Conditions on items i, and their arguments.
#[derive(Default)]
pub struct Conditions {
    pub conditions: Vec<String>,
    pub args: Vec<Val>,
}

impl Conditions {
    fn add(&mut self, condition: impl Into<String>, args: impl IntoIterator<Item = Val>) {
        self.conditions.push(condition.into());
        self.args.extend(args);
    }

    pub fn clause(&self) -> String {
        self.conditions.join(" AND ")
    }
}

fn escaped(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_")
}

fn containing(s: &str) -> Val {
    text(format!("%{}%", escaped(s)))
}

/// The four licence kinds in SQL, by the same rule as licence.Kind: a licence that says too little
/// is the narrower kind, and an item with no licence yet is a personal copy.
fn licence_kind(kind: &str) -> Option<String> {
    let spdx = "UPPER(COALESCE(l.spdx_or_cc, ''))";
    let free = format!(
        "l.type IN ('public_domain', 'own_work') OR (l.type = 'creative_commons' AND {spdx} LIKE 'CC0%')"
    );
    let open = format!(
        "(l.type = 'open_other' AND l.share_allowed = 1) OR (l.type = 'creative_commons' AND {spdx} LIKE 'CC-BY%' AND {spdx} NOT LIKE '%-NC%' AND {spdx} NOT LIKE '%-ND%')"
    );
    let among = |c: &str| format!("i.id IN (SELECT l.item_id FROM licences l WHERE {c})");
    Some(match kind {
        "free" => among(&free),
        "open" => among(&open),
        "read" => among(&format!(
            "l.type = 'creative_commons' AND NOT ({free}) AND NOT ({open})"
        )),
        "personal" => format!(
            "(i.id NOT IN (SELECT item_id FROM licences) OR {})",
            among(
                "l.type IN ('personal_purchase', 'unknown') OR (l.type = 'open_other' AND l.share_allowed = 0)"
            )
        ),
        _ => return None,
    })
}

pub fn conditions(p: &Filter) -> Conditions {
    let mut c = Conditions::default();
    c.add("i.deleted_at IS NULL", []);
    if !p.kind.is_empty() {
        c.add("i.kind = ?", [text(&p.kind)]);
    }
    if !p.folder_id.is_empty() {
        c.add(
            "EXISTS (SELECT 1 FROM files f WHERE f.item_id = i.id AND f.folder_id = ? AND f.deleted_at IS NULL)",
            [text(&p.folder_id)],
        );
    }
    if !p.author.is_empty() {
        c.add(
            "i.id IN (SELECT ip.item_id FROM item_people ip JOIN people pe ON pe.id = ip.person_id
			WHERE pe.name LIKE ? ESCAPE '\\')",
            [containing(&p.author)],
        );
    }
    if !p.text.is_empty() {
        c.add(
            "(i.title LIKE ? ESCAPE '\\' OR i.subtitle LIKE ? ESCAPE '\\')",
            [containing(&p.text), containing(&p.text)],
        );
    }
    let facet = "EXISTS (SELECT 1 FROM item_facets x WHERE x.item_id = i.id AND";
    match (p.facet.is_empty(), p.value.is_empty()) {
        (false, false) => c.add(
            format!("{facet} x.facet = ? AND x.value = ?)"),
            [text(&p.facet), text(&p.value)],
        ),
        (false, true) => c.add(format!("{facet} x.facet = ?)"), [text(&p.facet)]),
        (true, false) => c.add(format!("{facet} x.value = ?)"), [text(&p.value)]),
        (true, true) => {}
    }
    if p.needs_licence {
        c.add("i.id NOT IN (SELECT item_id FROM licences)", []);
    }
    if p.added_since > 0 {
        c.add("i.created_at >= ?", [Val::Int(p.added_since)]);
    }
    // The four plain groups the interface shows: open licences that allow sharing count as Free to
    // share, and an unknown licence counts as Personal copy.
    let among = "i.id IN (SELECT item_id FROM licences WHERE";
    match p.licence_type.as_str() {
        "" => {}
        "creative_commons" => c.add(
            format!("{among} type = 'creative_commons' OR (type = 'open_other' AND share_allowed = 1))"),
            [],
        ),
        "personal_purchase" => c.add(
            format!("{among} type IN ('personal_purchase', 'unknown') OR (type = 'open_other' AND share_allowed = 0))"),
            [],
        ),
        other => c.add(format!("{among} type = ?)"), [text(other)]),
    }
    if let Some(kind) = licence_kind(&p.licence_kind) {
        c.add(kind, []);
    }
    for (facet, v) in [("type", &p.book_type), ("tradition", &p.tradition)] {
        let chosen = format!("SELECT x.item_id FROM item_facets x WHERE x.facet = '{facet}'");
        match v.as_str() {
            "" => {}
            "none" => c.add(format!("i.id NOT IN ({chosen})"), []),
            v => c.add(format!("i.id IN ({chosen} AND x.value = ?)"), [text(v)]),
        }
    }
    let set = "EXISTS (SELECT 1 FROM item_facets x WHERE x.item_id = i.id AND x.facet IN ('type', 'tradition') AND x.origin";
    match p.set_by.as_str() {
        "auto" => c.add(format!("{set} <> 'user')"), []),
        "user" => c.add(format!("{set} = 'user')"), []),
        _ => {}
    }
    if p.author_any {
        c.add(
            "EXISTS (SELECT 1 FROM item_people ip WHERE ip.item_id = i.id AND ip.role = 'author')",
            [],
        );
    }
    if !p.author_exact.is_empty() {
        c.add(
            "EXISTS (SELECT 1 FROM item_people ip JOIN people pe ON pe.id = ip.person_id
			WHERE ip.item_id = i.id AND ip.role = 'author' AND pe.name = ?)",
            [text(&p.author_exact)],
        );
    }
    if !p.language.is_empty() {
        c.add(
            "(i.language = ? OR i.language LIKE ? ESCAPE '\\')",
            [
                text(&p.language),
                text(format!("{}-%", escaped(&p.language))),
            ],
        );
    }
    if p.year_from > 0 {
        c.add("i.year >= ?", [Val::Int(p.year_from)]);
    }
    if p.year_to > 0 {
        c.add("i.year > 0 AND i.year <= ?", [Val::Int(p.year_to)]);
    }
    c
}

/// One page of the books library.items asks for, with their licence columns, and how many match.
pub fn page(tx: &mut Tx, mut p: Filter) -> Res {
    p.limit = if p.limit <= 0 { 100 } else { p.limit.min(1000) };
    let mut c = conditions(&p);
    if !p.collection_id.is_empty() {
        let more = collections::conditions_of(tx, &p.collection_id)?;
        c.conditions.extend(more.conditions);
        c.args.extend(more.args);
    }
    let from = format!(
        "FROM items i LEFT JOIN licences l ON l.item_id = i.id WHERE {}",
        c.clause()
    );
    let total = tx
        .first(&format!("SELECT COUNT(*) AS n {from}"), &c.args)?
        .map_or(0, |r| int(&r, "n"));
    let mut args = c.args;
    args.extend([Val::Int(p.limit), Val::Int(p.offset)]);
    let rows = tx.query(
        &format!(
            "SELECT i.id, i.kind, i.title, i.subtitle, i.year, i.language,
		l.type AS licence, l.origin AS origin, l.share_allowed AS share, l.spdx_or_cc AS spdx, l.commercial_allowed AS commercial,
		l.export_limit AS export_limit {from} ORDER BY i.title COLLATE NOCASE, i.id LIMIT ? OFFSET ?"
        ),
        &args,
    )?;
    let rows: Vec<Json> = rows.iter().map(|r| r.json()).collect();
    Ok(json!({"total": total, "rows": rows}))
}
