//! The kinds of thing an export holds, each backed by one table. Kinds and xFormat slugs follow
//! docs.any.org/database/data-types.

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Text,
    Number,
    /// Stored as UTC milliseconds.
    DateTime,
    /// Stored as an ISO date.
    Date,
    Choice(&'static [&'static str]),
    /// The target type.
    Relation(&'static str),
    /// Stored as JSON text.
    Json,
    /// The body, written to the .md file.
    Body,
}

#[derive(Clone, Copy)]
pub struct Field {
    /// Property name.
    pub name: &'static str,
    pub column: &'static str,
    pub kind: Kind,
}

#[derive(Clone, Copy)]
pub struct Type {
    pub name: &'static str,
    pub table: &'static str,
    /// The person's word that selects it.
    pub group: &'static str,
    pub key: &'static [&'static str],
    pub fields: &'static [Field],
    /// Carries an anchor through anchor_id.
    pub anchor: bool,
}

const fn f(name: &'static str, column: &'static str, kind: Kind) -> Field {
    Field { name, column, kind }
}

/// A property named as its column.
const fn same(name: &'static str, kind: Kind) -> Field {
    f(name, name, kind)
}

const fn ts(name: &'static str) -> Field {
    same(name, Kind::DateTime)
}

const fn t(
    name: &'static str,
    table: &'static str,
    group: &'static str,
    key: &'static [&'static str],
    fields: &'static [Field],
) -> Type {
    Type {
        name,
        table,
        group,
        key,
        fields,
        anchor: false,
    }
}

const fn anchored(t: Type) -> Type {
    Type { anchor: true, ..t }
}

const ID: &[&str] = &["id"];

pub const TYPES: &[Type] = &[
    t(
        "folder",
        "folders",
        "folder",
        ID,
        &[
            same("name", Kind::Text),
            f("parent", "parent_id", Kind::Relation("folder")),
            f("position", "sort", Kind::Number),
            ts("created_at"),
            ts("updated_at"),
            ts("deleted_at"),
        ],
    ),
    anchored(t(
        "note",
        "notes",
        "note",
        ID,
        &[
            same("title", Kind::Text),
            f("body", "body_md", Kind::Body),
            f("folder", "folder_id", Kind::Relation("folder")),
            ts("created_at"),
            ts("updated_at"),
            ts("deleted_at"),
        ],
    )),
    t(
        "note_tag",
        "note_tags",
        "note",
        &["note_id", "tag"],
        &[
            f("note", "note_id", Kind::Relation("note")),
            same("tag", Kind::Text),
        ],
    ),
    anchored(t(
        "highlight",
        "highlights",
        "highlight",
        ID,
        &[
            same("style", Kind::Text),
            ts("created_at"),
            ts("deleted_at"),
        ],
    )),
    t(
        "list",
        "lists",
        "list",
        ID,
        &[
            same("kind", Kind::Choice(&["verses", "words", "excerpts"])),
            same("name", Kind::Text),
            ts("created_at"),
            ts("updated_at"),
            ts("deleted_at"),
        ],
    ),
    anchored(t(
        "list_entry",
        "list_entries",
        "list",
        ID,
        &[
            f("list", "list_id", Kind::Relation("list")),
            same("word", Kind::Text),
            same("language", Kind::Text),
            same("note", Kind::Text),
            same("position", Kind::Number),
            same("strong", Kind::Text),
            same("lemma", Kind::Text),
            same("attribution", Kind::Text),
        ],
    )),
    t(
        "collection",
        "collections",
        "collection",
        ID,
        &[
            f("parent", "parent_id", Kind::Relation("collection")),
            same("name", Kind::Text),
            same("kind", Kind::Choice(&["manual", "rule"])),
            f("rule", "rule_json", Kind::Json),
            same("position", Kind::Number),
            ts("created_at"),
            ts("updated_at"),
            ts("deleted_at"),
        ],
    ),
    t(
        "collection_item",
        "collection_items",
        "collection",
        &["collection_id", "item_id"],
        &[
            f("collection", "collection_id", Kind::Relation("collection")),
            f("item", "item_id", Kind::Relation("item")),
            same("position", Kind::Number),
        ],
    ),
    t(
        "reading_plan",
        "reading_plans",
        "reading_plan",
        ID,
        &[
            same("name", Kind::Text),
            same("start_date", Kind::Date),
            same("weekdays", Kind::Number),
            same("template", Kind::Text),
            ts("created_at"),
            ts("deleted_at"),
        ],
    ),
    t(
        "plan_schedule",
        "plan_schedule",
        "reading_plan",
        &["plan_id", "day_no"],
        &[
            f("plan", "plan_id", Kind::Relation("reading_plan")),
            same("day_no", Kind::Number),
            f("date", "day_date", Kind::Date),
        ],
    ),
    t(
        "plan_day",
        "plan_days",
        "reading_plan",
        &["plan_id", "day_no", "verse_start"],
        &[
            f("plan", "plan_id", Kind::Relation("reading_plan")),
            same("day_no", Kind::Number),
            same("verse_start", Kind::Number),
            same("verse_end", Kind::Number),
            f("item", "item_id", Kind::Relation("item")),
            f("locator", "locator_json", Kind::Json),
        ],
    ),
    t(
        "plan_progress",
        "plan_progress",
        "reading_plan",
        &["plan_id", "day_no"],
        &[
            f("plan", "plan_id", Kind::Relation("reading_plan")),
            same("day_no", Kind::Number),
            ts("completed_at"),
        ],
    ),
    t(
        "document",
        "documents",
        "document",
        ID,
        &[
            same("kind", Kind::Text),
            same("title", Kind::Text),
            f("body", "body_md", Kind::Body),
            f("outline", "outline_json", Kind::Json),
            f("folder", "folder_id", Kind::Relation("folder")),
            same("preached_on", Kind::Date),
            same("theme", Kind::Text),
            ts("created_at"),
            ts("updated_at"),
            ts("deleted_at"),
        ],
    ),
];

/// The catalogue rows that exported data refers to, so references still resolve in a library that
/// lacks them. Import creates a missing item but never changes an existing one.
pub const ITEM: Type = t(
    "item",
    "items",
    "",
    ID,
    &[
        same("kind", Kind::Text),
        same("title", Kind::Text),
        same("subtitle", Kind::Text),
        same("language", Kind::Text),
        same("year", Kind::Number),
        same("publisher", Kind::Text),
        same("series", Kind::Text),
        same("series_no", Kind::Text),
        same("isbn", Kind::Text),
        same("source", Kind::Text),
        same("source_ref", Kind::Text),
        same("module_id", Kind::Text),
        ts("created_at"),
        ts("updated_at"),
        ts("deleted_at"),
    ],
);

pub const ANCHOR: Type = t("anchor", "anchors", "", ID, &[]);

pub const ANCHOR_FIELDS: &[Field] = &[
    same("verse_start", Kind::Number),
    same("verse_end", Kind::Number),
    same("versification", Kind::Text),
    f("item", "item_id", Kind::Relation("item")),
    f("locator", "locator_json", Kind::Json),
];

/// The names a caller can pass to choose what to export or import.
pub const GROUPS: &[&str] = &[
    "note",
    "highlight",
    "list",
    "collection",
    "reading_plan",
    "document",
    "folder",
];
