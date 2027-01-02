//! Saving, history and merging for library.db (ADR 0004, ADR 0013). The Go app (internal/store)
//! owns the transaction and calls these on its connection; nothing here begins or commits.
//!
//! The change history is shared between devices, so what is written to it must not depend on which
//! program wrote it: rows are JSON objects with their columns in order, whole numbers without a
//! decimal point and blobs in base64, as the Go program wrote them.

mod merge;
pub(crate) mod sql;
mod value;

pub(crate) use merge::{Change, compact, insert, materialize};
use rusqlite::ffi::sqlite3;
use serde::Deserialize;
use serde_json::{Map, Value as Json};
use sql::Conn;
pub use value::{Row, Val, text};
pub(crate) use value::{base64, unbase64};

/// A table as the schema describes it (internal/store reads it when the library opens).
#[derive(Deserialize, Clone)]
pub struct Table {
    pub name: String,
    pub columns: Vec<String>,
    /// Primary key columns in key order.
    pub pk: Vec<String>,
    /// Has deleted_at, so deletes are soft.
    pub soft: bool,
}

impl Table {
    pub fn has(&self, column: &str) -> bool {
        self.columns.iter().any(|c| c == column)
    }

    pub fn is_key(&self, column: &str) -> bool {
        self.pk.iter().any(|c| c == column)
    }

    pub fn key_clause(&self, key: &Row) -> (String, Vec<Val>) {
        let parts: Vec<String> = self.pk.iter().map(|c| format!("{c} = ?")).collect();
        let args = self.pk.iter().map(|c| key.value(c)).collect();
        (parts.join(" AND "), args)
    }

    /// The id column for ordinary tables, or the key values as a JSON array otherwise.
    pub fn object_id(&self, key: &Row) -> String {
        if self.pk.len() == 1
            && self.pk[0] == "id"
            && let Val::Text(s) = key.value("id")
        {
            return s;
        }
        value::text(&Json::Array(
            self.pk.iter().map(|c| key.value(c).json()).collect(),
        ))
    }

    /// The inverse of object_id.
    pub fn parse_object_id(&self, id: &str) -> Result<Row, String> {
        let mut key = Row::default();
        if self.pk.len() == 1 && self.pk[0] == "id" {
            key.set("id", Val::Text(id.into()));
            return Ok(key);
        }
        match serde_json::from_str::<Vec<Json>>(id) {
            Ok(values) if values.len() == self.pk.len() => {
                for (c, v) in self.pk.iter().zip(values) {
                    key.set(c, Val::from_json(&v));
                }
                Ok(key)
            }
            _ => Err(format!("bad object ID {id:?}")),
        }
    }
}

/// An id and clock value for one history entry. internal/store makes them.
#[derive(Deserialize, Clone)]
pub struct Stamp {
    pub id: String,
    pub hlc: String,
}

#[derive(Deserialize)]
pub struct Meta {
    pub device: String,
    pub command: String,
    pub now: i64,
    /// One for each entry the call may write.
    pub stamps: Vec<Stamp>,
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
enum Request {
    Get {
        table: Table,
        key: Json,
    },
    Create {
        table: Table,
        row: Json,
        meta: Meta,
    },
    Update {
        table: Table,
        key: Json,
        fields: Json,
        meta: Meta,
    },
    Delete {
        table: Table,
        key: Json,
        deleted: i64,
        meta: Meta,
    },
    Purge {
        table: Table,
        key: Json,
        meta: Meta,
    },
    Insert {
        table: Table,
        change: merge::Change,
    },
    Materialize {
        table: Table,
        id: String,
        text: Vec<String>,
        now: i64,
    },
    Compact {
        changes: Vec<merge::Change>,
    },
    Replay {
        changes: Vec<merge::Change>,
        change: String,
    },
}

#[derive(Debug)]
pub enum Error {
    /// No row has the key.
    NotFound,
    Other(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::NotFound => f.write_str("not found"),
            Error::Other(e) => f.write_str(e),
        }
    }
}

impl From<String> for Error {
    fn from(s: String) -> Self {
        Error::Other(s)
    }
}

pub type Res<T> = Result<T, Error>;

struct Log<'a> {
    conn: &'a Conn,
    table: &'a Table,
    meta: &'a Meta,
    used: usize,
}

impl Log<'_> {
    fn add(
        &mut self,
        key: &Row,
        op: &str,
        field: Option<&str>,
        before: Option<Json>,
        after: Option<Json>,
    ) -> Res<()> {
        let stamp = self
            .meta
            .stamps
            .get(self.used)
            .ok_or_else(|| "store: too few stamps".to_string())?;
        self.used += 1;
        let text = |v: Option<Json>| match v {
            None | Some(Json::Null) => Val::Null,
            Some(v) => Val::Text(value::text(&v)),
        };
        self.conn.run(
            "INSERT INTO changes
		(id, device_id, hlc, command, object_type, object_id, op, field, before_json, after_json, created_at)
		VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            &[
                Val::Text(stamp.id.clone()),
                Val::Text(self.meta.device.clone()),
                Val::Text(stamp.hlc.clone()),
                Val::Text(self.meta.command.clone()),
                Val::Text(self.table.name.clone()),
                Val::Text(self.table.object_id(key)),
                Val::Text(op.into()),
                field.map_or(Val::Null, |f| Val::Text(f.into())),
                text(before),
                text(after),
                Val::Int(self.meta.now),
            ],
        )?;
        Ok(())
    }
}

fn row(conn: &Conn, table: &Table, key: &Row) -> Res<Option<Row>> {
    let (clause, args) = table.key_clause(key);
    Ok(conn
        .query(
            &format!("SELECT * FROM {} WHERE {clause}", table.name),
            &args,
        )?
        .into_iter()
        .next())
}

fn must(conn: &Conn, table: &Table, key: &Row) -> Res<Row> {
    row(conn, table, key)?.ok_or(Error::NotFound)
}

pub fn insert_row(conn: &Conn, table: &str, row: &Row) -> Res<()> {
    let cols: Vec<&str> = row.0.iter().map(|(c, _)| c.as_str()).collect();
    let args: Vec<Val> = row.0.iter().map(|(_, v)| v.clone()).collect();
    let marks = vec!["?"; cols.len()].join(", ");
    conn.run(
        &format!("INSERT INTO {table} ({}) VALUES ({marks})", cols.join(", ")),
        &args,
    )?;
    Ok(())
}

fn key_of(table: &Table, row: &Row) -> Row {
    let mut key = Row::default();
    for c in &table.pk {
        key.set(c, row.value(c));
    }
    key
}

fn dispatch(conn: &Conn, request: Request) -> Res<Json> {
    match request {
        Request::Get { table, key } => Ok(must(conn, &table, &Row::from_wire(&key)?)?.wire()),
        Request::Create {
            table,
            row: new,
            meta,
        } => {
            let new = Row::from_wire(&new)?;
            insert_row(conn, &table.name, &new)?;
            let key = key_of(&table, &new);
            let full = must(conn, &table, &key)?;
            let mut log = Log {
                conn,
                table: &table,
                meta: &meta,
                used: 0,
            };
            log.add(&key, "create", None, None, Some(full.json()))?;
            Ok(Json::Null)
        }
        Request::Update {
            table,
            key,
            fields,
            meta,
        } => {
            let (key, fields) = (Row::from_wire(&key)?, Row::from_wire(&fields)?);
            let before = must(conn, &table, &key)?;
            let mut log = Log {
                conn,
                table: &table,
                meta: &meta,
                used: 0,
            };
            for (c, new) in &fields.0 {
                if table.is_key(c) {
                    return Err(Error::Other(format!(
                        "store: {}.{c} is part of the key and cannot change",
                        table.name
                    )));
                }
                let old = before.value(c);
                if old.same(new) {
                    continue;
                }
                let (clause, mut args) = table.key_clause(&key);
                args.insert(0, new.clone());
                conn.run(
                    &format!("UPDATE {} SET {c} = ? WHERE {clause}", table.name),
                    &args,
                )?;
                log.add(&key, "update", Some(c), Some(old.json()), Some(new.json()))?;
            }
            Ok(Json::Null)
        }
        Request::Delete {
            table,
            key,
            deleted,
            meta,
        } => {
            let key = Row::from_wire(&key)?;
            let before = must(conn, &table, &key)?;
            let (clause, mut args) = table.key_clause(&key);
            if table.soft {
                args.insert(0, Val::Int(deleted));
                conn.run(
                    &format!("UPDATE {} SET deleted_at = ? WHERE {clause}", table.name),
                    &args,
                )?;
            } else {
                conn.run(&format!("DELETE FROM {} WHERE {clause}", table.name), &args)?;
            }
            let mut log = Log {
                conn,
                table: &table,
                meta: &meta,
                used: 0,
            };
            log.add(&key, "delete", None, Some(before.json()), None)?;
            Ok(Json::Null)
        }
        Request::Purge { table, key, meta } => {
            let key = Row::from_wire(&key)?;
            must(conn, &table, &key)?;
            let (clause, args) = table.key_clause(&key);
            conn.run(&format!("DELETE FROM {} WHERE {clause}", table.name), &args)?;
            merge::erase(conn, &table.name, &table.object_id(&key))?;
            let mut log = Log {
                conn,
                table: &table,
                meta: &meta,
                used: 0,
            };
            log.add(&key, "delete", Some("purge"), None, None)?;
            Ok(Json::Null)
        }
        Request::Insert { table, change } => Ok(Json::Bool(merge::insert(conn, &table, change)?)),
        Request::Materialize {
            table,
            id,
            text,
            now,
        } => merge::materialize(conn, &table, &id, &text, now),
        Request::Compact { changes } => Ok(merge::compact(&changes)),
        Request::Replay { changes, change } => Ok(merge::replay(&changes, &change)),
    }
}

/// Runs one request on db. The reply is {"ok": ...}, {"not_found": true} or {"err": "..."}.
pub fn call(db: *mut sqlite3, request: &[u8]) -> String {
    let conn = Conn(db);
    let run = || -> Res<Json> {
        let request: Request =
            serde_json::from_slice(request).map_err(|e| format!("store: {e}"))?;
        dispatch(&conn, request)
    };
    let mut reply = Map::new();
    match run() {
        Ok(v) => reply.insert("ok".into(), v),
        Err(Error::NotFound) => reply.insert("not_found".into(), true.into()),
        Err(Error::Other(e)) => reply.insert("err".into(), e.into()),
    };
    Json::Object(reply).to_string()
}
