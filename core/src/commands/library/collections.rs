//! Collections group books. The built-in groupings (type, tradition, year, author) are computed from
//! book details and have no rows; the user's own collections are rows in collections, either
//! hand-picked (their books are in collection_items) or by rule (rule_json, see docs/collections.md).

use super::filter::{Conditions, Filter, conditions};
use super::{BATCH, authors_of, existing_items, marks, strings};
use crate::commands::tx::{Tx, by_id, int, nullable, row, string, text};
use crate::commands::{Res, bad_params, not_found, params, stored};
use crate::store::{Row, Val};
use serde::{Deserialize, Serialize};
use serde_json::{Value as Json, json};
use std::collections::{BTreeMap, HashMap, HashSet};

const RULE_VERSION: i64 = 1;
const ALL: &str = "b:all";

/// The types a book can have, as the app lists them (internal/library/classify.go).
const BOOK_TYPES: &[&str] = &[
    "Bible",
    "Commentary (Old Testament)",
    "Commentary (New Testament)",
    "Commentary (whole Bible)",
    "Dictionary or encyclopedia",
    "Lexicon or grammar",
    "Theology",
    "Church history",
    "Devotional",
    "Sermons",
    "Biography",
    "Monograph (other)",
    "Fiction",
    "Other",
];

const LICENCE_TYPES: &[&str] = &[
    "public_domain",
    "creative_commons",
    "open_other",
    "personal_purchase",
    "own_work",
    "unknown",
];

const LICENCE_KINDS: &[&str] = &["free", "open", "read", "personal"];

fn is_zero(n: &i64) -> bool {
    *n == 0
}

/// A book matches a rule when it meets every condition given. The fields are in the order the app
/// stores them.
#[derive(Serialize, Deserialize, Default, Clone)]
#[serde(default)]
pub struct Rule {
    #[serde(skip_serializing_if = "is_zero")]
    pub version: i64,
    #[serde(rename = "type", skip_serializing_if = "String::is_empty")]
    pub book_type: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub tradition: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub author: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub text: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub language: String,
    #[serde(skip_serializing_if = "is_zero")]
    pub year_from: i64,
    #[serde(skip_serializing_if = "is_zero")]
    pub year_to: i64,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub folder_id: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub licence: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub licence_kind: String,
}

impl Rule {
    fn check(&self) -> Res<()> {
        if self.version != 0 && self.version != RULE_VERSION {
            return Err(bad_params(format!(
                "rule version {} is not known; this app reads version {RULE_VERSION}",
                self.version
            )));
        }
        let given = [
            &self.book_type,
            &self.tradition,
            &self.author,
            &self.text,
            &self.language,
            &self.folder_id,
            &self.licence,
            &self.licence_kind,
        ];
        let known = |v: &String, list: &[&str]| v.is_empty() || list.contains(&v.as_str());
        let problem = if given.iter().all(|s| s.is_empty()) && self.year_from == 0 && self.year_to == 0
        {
            "a rule needs at least one condition".to_string()
        } else if self.book_type != "none" && !known(&self.book_type, BOOK_TYPES) {
            format!(
                "{:?} is not a type; the types are {}",
                self.book_type,
                BOOK_TYPES.join(", ")
            )
        } else if !known(&self.licence, LICENCE_TYPES) {
            format!("{:?} is not a licence type", self.licence)
        } else if !known(&self.licence_kind, LICENCE_KINDS) {
            format!(
                "{:?} is not a licence kind; the kinds are free, open, read and personal",
                self.licence_kind
            )
        } else if self.year_from < 0
            || self.year_to < 0
            || (self.year_to > 0 && self.year_from > self.year_to)
        {
            "the first year must not be after the last".to_string()
        } else {
            return Ok(());
        };
        Err(bad_params(problem))
    }

    fn parse(raw: &str) -> Res<Rule> {
        let r: Rule =
            serde_json::from_str(raw).map_err(|e| format!("collection rule: {e}"))?;
        if r.version > RULE_VERSION {
            return Err(format!(
                "collection rule version {} is newer than this app understands",
                r.version
            )
            .into());
        }
        Ok(r)
    }
}

// The tree ------------------------------------------------------------------------------------

/// One entry in the collections tree.
#[derive(Serialize, Default)]
struct Node {
    id: String,
    name: String,
    kind: String,
    count: i64,
    parent_id: String,
    position: i64,
    rule: Option<Rule>,
    children: Vec<Node>,
    has_children: bool,
}

impl Node {
    fn builtin(id: impl Into<String>, name: impl Into<String>, count: i64, parent: &str) -> Node {
        Node {
            id: id.into(),
            name: name.into(),
            kind: "builtin".into(),
            count,
            parent_id: parent.into(),
            ..Node::default()
        }
    }
}

fn count(tx: &Tx, sql: &str, args: &[Val]) -> Res<i64> {
    Ok(tx.first(sql, args)?.map_or(0, |r| int(&r, "n")))
}

fn by_name(a: &str, b: &str) -> std::cmp::Ordering {
    a.to_lowercase().cmp(&b.to_lowercase()).then_with(|| a.cmp(b))
}

/// Leaves out the deleted books. With none it adds nothing, which keeps counts on the index alone.
struct Gone {
    sql: &'static str,
    args: Vec<Val>,
}

/// The values of a facet with the number of books having each.
fn facet_group(tx: &Tx, facet: &str, name: &str, total: i64, gone: &Gone) -> Res<Node> {
    let mut group = Node::builtin(format!("b:{facet}"), name, 0, "");
    let mut args = vec![text(facet)];
    args.extend(gone.args.iter().cloned());
    let sql = format!(
        "SELECT value, COUNT(*) AS n FROM item_facets WHERE facet = ?{} GROUP BY value",
        gone.sql
    );
    let mut counts = HashMap::new();
    for r in tx.query(&sql, &args)? {
        group.count += int(&r, "n"); // a book has one value of each of these facets
        counts.insert(string(&r, "value"), int(&r, "n"));
    }
    let mut order: Vec<&str> = if facet == "type" {
        BOOK_TYPES.to_vec()
    } else {
        Vec::new()
    };
    let mut extra: Vec<&str> = counts
        .keys()
        .map(String::as_str)
        .filter(|v| !order.contains(v))
        .collect();
    extra.sort_by(|a, b| by_name(a, b));
    order.extend(extra);
    for v in order {
        if let Some(&n) = counts.get(v) {
            let node = Node::builtin(format!("b:{facet}:{v}"), v, n, &group.id);
            group.children.push(node);
        }
    }
    let none = total - group.count;
    if none > 0 {
        let node = Node::builtin(format!("b:{facet}:none"), "Not set yet", none, &group.id);
        group.children.push(node);
    }
    Ok(group)
}

fn ordinal(n: i64) -> String {
    let suffix = match (n % 10, n % 100) {
        (_, 11..=13) => "th",
        (1, _) => "st",
        (2, _) => "nd",
        (3, _) => "rd",
        _ => "th",
    };
    format!("{n}{suffix}")
}

/// Books by century, then by decade. Books with no year are left out.
fn year_group(tx: &Tx) -> Res<Node> {
    let mut group = Node::builtin("b:year", "Year", 0, "");
    let mut centuries: BTreeMap<i64, (i64, BTreeMap<String, Node>)> = BTreeMap::new();
    let rows = tx.query(
        "SELECT year, COUNT(*) AS n FROM items WHERE deleted_at IS NULL AND year > 0 GROUP BY year",
        &[],
    )?;
    for r in rows {
        let (y, n) = (int(&r, "year"), int(&r, "n"));
        group.count += n;
        let c = y / 100 + 1;
        let century = centuries.entry(c).or_default();
        century.0 += n;
        let d = y / 10 * 10;
        let id = format!("b:year:d{d}");
        let decade = century.1.entry(id.clone()).or_insert_with(|| {
            Node::builtin(id, format!("{d}s"), 0, &format!("b:year:c{c}"))
        });
        decade.count += n;
    }
    for (c, (n, decades)) in centuries {
        let name = format!("{} century", ordinal(c));
        let mut node = Node::builtin(format!("b:year:c{c}"), name, n, "b:year");
        node.children = decades.into_values().collect();
        group.children.push(node);
    }
    Ok(group)
}

/// Authors by name. They are only listed on request, as there can be thousands.
fn author_group(tx: &Tx, list: bool, gone: &Gone) -> Res<Node> {
    let mut group = Node::builtin("b:author", "Author", 0, "");
    let sql = format!(
        "SELECT COUNT(DISTINCT item_id) AS n FROM item_people WHERE role = 'author'{}",
        gone.sql
    );
    group.count = count(tx, &sql, &gone.args)?;
    group.has_children = group.count > 0;
    if !list || group.count == 0 {
        return Ok(group);
    }
    let sql = format!(
        "SELECT person_id, COUNT(*) AS n FROM item_people WHERE role = 'author'{} GROUP BY person_id",
        gone.sql
    );
    let by_person: HashMap<String, i64> = tx
        .query(&sql, &gone.args)?
        .iter()
        .map(|r| (string(r, "person_id"), int(r, "n")))
        .collect();
    // People with the same name are one author.
    let mut named: HashMap<String, i64> = HashMap::new();
    for r in tx.query("SELECT id, name FROM people", &[])? {
        if let Some(n) = by_person.get(&string(&r, "id")) {
            *named.entry(string(&r, "name")).or_default() += n;
        }
    }
    let mut names: Vec<(String, i64)> = named.into_iter().collect();
    names.sort_by(|a, b| by_name(&a.0, &b.0));
    for (name, n) in names {
        let node = Node::builtin(format!("b:author:{name}"), name, n, "b:author");
        group.children.push(node);
    }
    group.has_children = false;
    Ok(group)
}

fn builtin_tree(tx: &Tx, authors: bool) -> Res<Vec<Node>> {
    let total = count(
        tx,
        "SELECT COUNT(*) AS n FROM items WHERE deleted_at IS NULL",
        &[],
    )?;
    let dead = strings(tx, "SELECT id FROM items WHERE deleted_at IS NOT NULL", "id", &[])?;
    let gone = if dead.is_empty() {
        Gone { sql: "", args: Vec::new() }
    } else {
        Gone {
            sql: " AND item_id NOT IN (SELECT value FROM json_each(?))",
            args: vec![text(serde_json::to_string(&dead)?)],
        }
    };
    Ok(vec![
        Node::builtin(ALL, "All books", total, ""),
        facet_group(tx, "type", "Type", total, &gone)?,
        facet_group(tx, "tradition", "Tradition", total, &gone)?,
        year_group(tx)?,
        author_group(tx, authors, &gone)?,
    ])
}

/// The filter a built-in grouping's ID stands for.
fn builtin_filter(id: &str) -> Option<Filter> {
    let parts: Vec<&str> = id.splitn(3, ':').collect();
    let (group, value) = match parts[..] {
        ["b", group] => (group, None),
        ["b", group, value] => (group, Some(value)),
        _ => return None,
    };
    let mut f = Filter::default();
    match (group, value) {
        ("all", None) => {}
        ("type" | "tradition", None) => f.facet = group.into(),
        ("type", Some(v)) => f.book_type = v.into(),
        ("tradition", Some(v)) => f.tradition = v.into(),
        ("author", None) => f.author_any = true,
        ("author", Some(v)) => f.author_exact = v.into(),
        ("year", None) => f.year_from = 1,
        ("year", Some(v)) => {
            let century = v.starts_with('c');
            if !century && !v.starts_with('d') {
                return None;
            }
            let n: i64 = v[1..].parse().ok().filter(|&n| n > 0 && n < 1_000_000)?;
            if century {
                (f.year_from, f.year_to) = (((n - 1) * 100).max(1), n * 100 - 1);
            } else {
                (f.year_from, f.year_to) = (n.max(1), n + 9);
            }
        }
        _ => return None,
    }
    Some(f)
}

// The user's collections ----------------------------------------------------------------------

#[derive(Clone)]
struct Collection {
    id: String,
    parent: String,
    name: String,
    kind: String,
    rule: String,
    position: i64,
}

const SELECT: &str = "SELECT id, parent_id, name, kind, rule_json, position FROM collections";

fn collection(r: &Row) -> Collection {
    Collection {
        id: string(r, "id"),
        parent: string(r, "parent_id"),
        name: string(r, "name"),
        kind: string(r, "kind"),
        rule: string(r, "rule_json"),
        position: int(r, "position"),
    }
}

fn all(tx: &Tx) -> Res<Vec<Collection>> {
    let sql = format!("{SELECT} WHERE deleted_at IS NULL ORDER BY position, name COLLATE NOCASE, id");
    Ok(tx.query(&sql, &[])?.iter().map(collection).collect())
}

fn get(tx: &Tx, id: &str) -> Res<Collection> {
    tx.first(&format!("{SELECT} WHERE id = ? AND deleted_at IS NULL"), &[text(id)])?
        .map(|r| collection(&r))
        .ok_or_else(|| not_found(format!("no collection {id}")))
}

/// The conditions that pick a collection's books: a built-in grouping, a hand-picked collection or
/// a rule.
pub fn conditions_of(tx: &Tx, id: &str) -> Res<Conditions> {
    if id.starts_with("b:") {
        let f = builtin_filter(id).ok_or_else(|| not_found(format!("no grouping {id}")))?;
        return Ok(conditions(&f));
    }
    let c = get(tx, id)?;
    if c.kind == "manual" {
        return Ok(Conditions {
            conditions: vec![
                "EXISTS (SELECT 1 FROM collection_items ci WHERE ci.collection_id = ? AND ci.item_id = i.id)".into(),
            ],
            args: vec![text(id)],
        });
    }
    Ok(conditions(&Filter::from(&Rule::parse(&c.rule)?)))
}

fn matching(tx: &Tx, c: &Conditions) -> Res<i64> {
    let sql = format!("SELECT COUNT(*) AS n FROM items i WHERE {}", c.clause());
    count(tx, &sql, &c.args)
}

fn count_of(tx: &Tx, id: &str) -> Res<i64> {
    matching(tx, &conditions_of(tx, id)?)
}

fn user_tree(tx: &Tx) -> Res<Vec<Node>> {
    let rows = all(tx)?;
    if rows.is_empty() {
        return Ok(Vec::new());
    }
    let manual: HashMap<String, i64> = tx
        .query(
            "SELECT ci.collection_id, COUNT(*) AS n FROM collection_items ci
		JOIN items i ON i.id = ci.item_id AND i.deleted_at IS NULL GROUP BY ci.collection_id",
            &[],
        )?
        .iter()
        .map(|r| (string(r, "collection_id"), int(r, "n")))
        .collect();
    let mut nodes = HashMap::new();
    for c in &rows {
        let mut node = Node {
            id: c.id.clone(),
            name: c.name.clone(),
            kind: c.kind.clone(),
            parent_id: c.parent.clone(),
            position: c.position,
            ..Node::default()
        };
        if c.kind == "manual" {
            node.count = manual.get(&c.id).copied().unwrap_or(0);
        } else {
            let rule = Rule::parse(&c.rule)?;
            node.count = matching(tx, &conditions(&Filter::from(&rule)))?;
            node.rule = Some(rule);
        }
        nodes.insert(c.id.clone(), node);
    }
    // Rows are in order, so children stay in order.
    let mut children: HashMap<&str, Vec<&str>> = HashMap::new();
    let mut top = Vec::new();
    for c in &rows {
        if nodes.contains_key(&c.parent) {
            children.entry(&c.parent).or_default().push(&c.id);
        } else {
            top.push(c.id.as_str());
        }
    }
    fn take(id: &str, nodes: &mut HashMap<String, Node>, children: &HashMap<&str, Vec<&str>>) -> Option<Node> {
        let mut node = nodes.remove(id)?;
        for child in children.get(id).into_iter().flatten() {
            node.children.extend(take(child, nodes, children));
        }
        Some(node)
    }
    Ok(top
        .into_iter()
        .filter_map(|id| {
            let mut node = take(id, &mut nodes, &children)?;
            node.parent_id.clear();
            Some(node)
        })
        .collect())
}

// Changing ------------------------------------------------------------------------------------

#[derive(Serialize)]
struct Described {
    id: String,
    name: String,
    kind: String,
    parent_id: String,
    rule: Option<Rule>,
    count: i64,
}

fn describe(tx: &Tx, id: &str) -> Res {
    let c = get(tx, id)?;
    let rule = match c.kind.as_str() {
        "rule" => Some(Rule::parse(&c.rule)?),
        _ => None,
    };
    Ok(serde_json::to_value(Described {
        count: count_of(tx, id)?,
        id: c.id,
        name: c.name,
        kind: c.kind,
        parent_id: c.parent,
        rule,
    })?)
}

fn next_position(tx: &Tx, parent: &str) -> Res<i64> {
    count(
        tx,
        "SELECT COALESCE(MAX(position), 0) + 1 AS n FROM collections
		WHERE deleted_at IS NULL AND COALESCE(parent_id, '') = ?",
        &[text(parent)],
    )
}

/// Puts books in a hand-picked collection, skipping ones already there.
fn add_books(tx: &mut Tx, id: &str, items: &[String]) -> Res<()> {
    if items.is_empty() {
        return Ok(());
    }
    let mut have = HashSet::new();
    for batch in items.chunks(BATCH) {
        let (marks, mut args) = marks(batch);
        args.insert(0, text(id));
        let sql = format!(
            "SELECT item_id FROM collection_items WHERE collection_id = ? AND item_id IN ({marks})"
        );
        have.extend(strings(tx, &sql, "item_id", &args)?);
    }
    let mut position = count(
        tx,
        "SELECT COALESCE(MAX(position), 0) AS n FROM collection_items WHERE collection_id = ?",
        &[text(id)],
    )?;
    for item in items {
        if !have.insert(item.clone()) {
            continue;
        }
        position += 1;
        let new = row([
            ("collection_id", text(id)),
            ("item_id", text(item)),
            ("position", Val::Int(position)),
        ]);
        tx.create("collection_items", &new)?;
    }
    Ok(())
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Create {
    name: String,
    parent_id: String,
    rule: Option<Rule>,
    item_ids: Option<Vec<String>>,
}

fn create(tx: &mut Tx, p: Create) -> Res {
    let name = p.name.trim();
    if name.is_empty() {
        return Err(bad_params("give the collection a name"));
    }
    let items = p.item_ids.as_deref().unwrap_or_default();
    if p.rule.is_some() && !items.is_empty() {
        return Err(bad_params("a collection is either hand-picked or by rule, not both"));
    }
    if !p.parent_id.is_empty() {
        get(tx, &p.parent_id)?;
    }
    let id = tx.new_id()?;
    let now = Val::Int(tx.ctx.now);
    let mut new = row([
        ("id", text(&id)),
        ("name", text(name)),
        ("kind", text("manual")),
        ("parent_id", nullable(&p.parent_id)),
        ("created_at", now.clone()),
        ("updated_at", now),
    ]);
    if let Some(mut rule) = p.rule {
        rule.check()?;
        rule.version = RULE_VERSION;
        new.set("kind", text("rule"));
        new.set("rule_json", text(stored(&rule)?));
    }
    let items = existing_items(tx, items)?;
    new.set("position", Val::Int(next_position(tx, &p.parent_id)?));
    tx.create("collections", &new)?;
    add_books(tx, &id, &items)?;
    describe(tx, &id)
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Update {
    id: String,
    name: Option<String>,
    parent_id: Option<String>,
    rule: Option<Rule>,
    #[serde(rename = "move")]
    direction: String,
}

/// Refuses a move that would put a collection inside itself or one of its own.
fn check_move(tx: &Tx, id: &str, parent: &str) -> Res<()> {
    if parent.is_empty() {
        return Ok(());
    }
    let all = all(tx)?;
    let up: HashMap<&str, &str> = all
        .iter()
        .map(|c| (c.id.as_str(), c.parent.as_str()))
        .collect();
    if !up.contains_key(parent) {
        return Err(not_found(format!("no collection {parent}")));
    }
    let mut at = parent;
    for _ in 0..=all.len() {
        if at.is_empty() {
            break;
        }
        if at == id {
            return Err(bad_params("a collection cannot go inside itself"));
        }
        at = up.get(at).copied().unwrap_or_default();
    }
    Ok(())
}

/// Swaps a collection with its neighbour, numbering its siblings 1, 2, 3... c is as it was before
/// this command changed it.
fn move_among(tx: &mut Tx, c: &Collection, direction: &str) -> Res<()> {
    let mut siblings = all(tx)?;
    siblings.retain(|o| o.parent == c.parent);
    let Some(at) = siblings.iter().position(|o| o.id == c.id) else {
        return Ok(());
    };
    let to = if direction == "down" {
        Some(at + 1)
    } else {
        at.checked_sub(1)
    };
    let Some(to) = to.filter(|&to| to < siblings.len()) else {
        return Ok(());
    };
    siblings.swap(at, to);
    for (i, o) in siblings.iter().enumerate() {
        let position = i as i64 + 1;
        if o.position != position {
            tx.update("collections", &by_id(&o.id), &row([("position", Val::Int(position))]))?;
        }
    }
    Ok(())
}

fn update(tx: &mut Tx, p: Update) -> Res {
    let c = get(tx, &p.id)?;
    let mut fields = Row::default();
    if let Some(name) = &p.name {
        if name.trim().is_empty() {
            return Err(bad_params("give the collection a name"));
        }
        fields.set("name", text(name.trim()));
    }
    if let Some(mut rule) = p.rule {
        if c.kind != "rule" {
            return Err(bad_params("only a collection made by rule has a rule"));
        }
        rule.check()?;
        rule.version = RULE_VERSION;
        fields.set("rule_json", text(stored(&rule)?));
    }
    if let Some(parent) = &p.parent_id {
        check_move(tx, &c.id, parent)?;
        if *parent != c.parent {
            fields.set("parent_id", nullable(parent));
            fields.set("position", Val::Int(next_position(tx, parent)?));
        }
    }
    if !fields.0.is_empty() {
        fields.set("updated_at", Val::Int(tx.ctx.now));
        tx.update("collections", &by_id(&c.id), &fields)?;
    }
    if !p.direction.is_empty() {
        move_among(tx, &c, &p.direction)?;
    }
    describe(tx, &p.id)
}

fn delete(tx: &mut Tx, id: &str) -> Res {
    get(tx, id)?;
    let all = all(tx)?;
    let mut doomed = vec![id.to_string()];
    let mut i = 0;
    while i < doomed.len() {
        for c in &all {
            if c.parent == doomed[i] && !doomed.contains(&c.id) {
                doomed.push(c.id.clone());
            }
        }
        i += 1;
    }
    // Everything that goes now goes with this one id (ADR 0015).
    let batch = tx.new_id()?;
    for id in &doomed {
        tx.update("collections", &by_id(id), &row([("deletion_batch", text(&batch))]))?;
        tx.delete("collections", &by_id(id))?;
    }
    Ok(json!({"deleted": doomed.len()}))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Members {
    collection_id: String,
    item_ids: Option<Vec<String>>,
}

fn hand_picked(tx: &Tx, id: &str) -> Res<()> {
    let c = get(tx, id)?;
    if c.kind != "manual" {
        return Err(bad_params(format!(
            "{:?} is made by a rule, so its books cannot be added or removed; change its rule instead",
            c.name
        )));
    }
    Ok(())
}

fn add(tx: &mut Tx, p: Members) -> Res {
    hand_picked(tx, &p.collection_id)?;
    let items = existing_items(tx, p.item_ids.as_deref().unwrap_or_default())?;
    let before = count_of(tx, &p.collection_id)?;
    add_books(tx, &p.collection_id, &items)?;
    let after = count_of(tx, &p.collection_id)?;
    Ok(json!({"changed": after - before, "count": after}))
}

fn remove(tx: &mut Tx, p: Members) -> Res {
    hand_picked(tx, &p.collection_id)?;
    let mut changed = 0;
    let mut seen = HashSet::new();
    for item in p.item_ids.iter().flatten() {
        if !seen.insert(item) {
            continue;
        }
        let key = row([
            ("collection_id", text(&p.collection_id)),
            ("item_id", text(item)),
        ]);
        if tx.get("collection_items", &key)?.is_some() {
            tx.delete("collection_items", &key)?;
            changed += 1;
        }
    }
    let count = count_of(tx, &p.collection_id)?;
    Ok(json!({"changed": changed, "count": count}))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Preview {
    rule: Rule,
    limit: i64,
}

fn preview(tx: &Tx, p: Preview) -> Res {
    p.rule.check()?;
    let c = conditions(&Filter::from(&p.rule));
    let total = matching(tx, &c)?;
    let limit = if p.limit <= 0 { 5 } else { p.limit.min(50) };
    let sql = format!(
        "SELECT i.id, i.title, i.year FROM items i WHERE {} ORDER BY i.title COLLATE NOCASE, i.id LIMIT ?",
        c.clause()
    );
    let mut args = c.args;
    args.push(Val::Int(limit));
    let rows = tx.query(&sql, &args)?;
    let ids: Vec<String> = rows.iter().map(|r| string(r, "id")).collect();
    let mut authors = authors_of(tx, &ids)?;
    let examples: Vec<Json> = rows
        .iter()
        .map(|r| {
            let id = string(r, "id");
            let authors = authors.remove(&id).unwrap_or_default();
            json!({"id": id, "title": string(r, "title"), "authors": authors, "year": int(r, "year")})
        })
        .collect();
    Ok(json!({"count": total, "examples": examples}))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Ask {
    id: String,
    authors: bool,
}

pub fn run(tx: &mut Tx, name: &str, p: Json) -> Res {
    match name {
        "collection.list" => {
            let p: Ask = params(p)?;
            let mut tree = builtin_tree(tx, p.authors)?;
            tree.extend(user_tree(tx)?);
            Ok(json!({"tree": tree}))
        }
        "collection.create" => create(tx, params(p)?),
        "collection.update" => update(tx, params(p)?),
        "collection.delete" => delete(tx, &params::<Ask>(p)?.id),
        "collection.add" => add(tx, params(p)?),
        "collection.remove" => remove(tx, params(p)?),
        "collection.preview" => preview(tx, params(p)?),
        // For the search filter.
        "collection.item_ids" => {
            let c = conditions_of(tx, &params::<Ask>(p)?.id)?;
            let sql = format!("SELECT i.id FROM items i WHERE {}", c.clause());
            Ok(strings(tx, &sql, "id", &c.args)?.into())
        }
        _ => Err(format!("core: no command {name}").into()),
    }
}
