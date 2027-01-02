//! A command's view of library.db: reads, and writes that go into the change history through
//! core/src/store, in the transaction the Go app opened.

use super::{Context, Res};
use crate::store::sql::Conn;
use crate::store::{Row, Val};
use serde_json::{Value as Json, json};
use std::collections::HashMap;

const CROCKFORD: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

/// A ULID, as store.NewID: 48 bits of milliseconds then 80 random bits, in Crockford base 32.
fn ulid(ms: i64, random: &[u8]) -> String {
    let mut n: u128 = (ms as u128 & 0xffff_ffff_ffff) << 80;
    for (i, &b) in random.iter().take(10).enumerate() {
        n |= (b as u128) << (72 - 8 * i);
    }
    (0..26)
        .map(|i| CROCKFORD[(n >> (125 - 5 * i) & 31) as usize] as char)
        .collect()
}

/// A hybrid logical clock value, "13-digit ms.5-digit counter.device", and the one after it.
fn next_stamp(last: &str, now: i64, device: &str) -> String {
    let mut parts = last.splitn(3, '.');
    let ms: i64 = parts.next().and_then(|p| p.parse().ok()).unwrap_or(0);
    let counter: i64 = parts.next().and_then(|p| p.parse().ok()).unwrap_or(0);
    let (ms, counter) = if now > ms {
        (now, 0)
    } else {
        (ms, counter + 1)
    };
    format!("{ms:013}.{counter:05}.{device}")
}

#[derive(Clone)]
struct Table {
    columns: Vec<String>,
    pk: Vec<String>,
    soft: bool,
}

pub struct Tx {
    conn: Conn,
    pub ctx: Context,
    hlc: String,
    stamped: bool,
    tables: HashMap<String, Table>,
}

impl Tx {
    pub fn new(conn: Conn, ctx: Context) -> Self {
        let hlc = ctx.hlc.clone();
        Tx {
            conn,
            ctx,
            hlc,
            stamped: false,
            tables: HashMap::new(),
        }
    }

    /// The last clock value written to the history, for the app's clock to move past.
    pub fn last_stamp(&self) -> Option<String> {
        self.stamped.then(|| self.hlc.clone())
    }

    pub fn query(&self, sql: &str, args: &[Val]) -> Res<Vec<Row>> {
        Ok(self.conn.query(sql, args)?)
    }

    pub fn first(&self, sql: &str, args: &[Val]) -> Res<Option<Row>> {
        Ok(self.query(sql, args)?.into_iter().next())
    }

    pub fn new_id(&self) -> Res<String> {
        let row = self.first("SELECT randomblob(10) AS r", &[])?;
        match row.map(|r| r.value("r")) {
            Some(Val::Blob(b)) => Ok(ulid(self.ctx.now, &b)),
            _ => Err("core: no random bytes".to_string().into()),
        }
    }

    fn table(&mut self, name: &str) -> Res<Table> {
        if let Some(t) = self.tables.get(name) {
            return Ok(t.clone());
        }
        let rows = self.query("SELECT name, pk FROM pragma_table_info(?)", &[text(name)])?;
        let mut columns = Vec::new();
        let mut keys = Vec::new();
        for r in &rows {
            let column = string(r, "name");
            if int(r, "pk") > 0 {
                keys.push((int(r, "pk"), column.clone()));
            }
            columns.push(column);
        }
        if columns.is_empty() {
            return Err(format!("store: no table {name}").into());
        }
        keys.sort();
        let table = Table {
            soft: columns.iter().any(|c| c == "deleted_at"),
            pk: keys.into_iter().map(|(_, c)| c).collect(),
            columns,
        };
        self.tables.insert(name.to_string(), table.clone());
        Ok(table)
    }

    /// A table as core/src/store takes it.
    pub fn store_table(&mut self, name: &str) -> Res<crate::store::Table> {
        let t = self.table(name)?;
        Ok(crate::store::Table {
            name: name.to_string(),
            columns: t.columns,
            pk: t.pk,
            soft: t.soft,
        })
    }

    /// The connection, for core/src/store's merging.
    pub fn conn(&self) -> &Conn {
        &self.conn
    }

    /// Runs one request of core/src/store. Missing rows are None.
    fn store(
        &mut self,
        op: &str,
        name: &str,
        mut request: Json,
        stamps: usize,
    ) -> Res<Option<Json>> {
        let table = self.table(name)?;
        request["op"] = op.into();
        request["table"] =
            json!({"name": name, "columns": table.columns, "pk": table.pk, "soft": table.soft});
        if stamps > 0 {
            let mut list = Vec::with_capacity(stamps);
            for _ in 0..stamps {
                self.hlc = next_stamp(&self.hlc, self.ctx.now, &self.ctx.device);
                list.push(json!({"id": self.new_id()?, "hlc": self.hlc}));
            }
            self.stamped = true;
            request["meta"] = json!({"device": self.ctx.device, "command": self.ctx.command,
                "now": self.ctx.now, "stamps": list});
        }
        let reply = crate::store::call(self.conn.0, request.to_string().as_bytes());
        let mut reply: Json = serde_json::from_str(&reply)?;
        if reply["not_found"] == true {
            return Ok(None);
        }
        if let Some(e) = reply["err"].as_str() {
            return Err(e.to_string().into());
        }
        Ok(Some(reply["ok"].take()))
    }

    fn found(v: Option<Json>, name: &str) -> Res<Json> {
        v.ok_or_else(|| super::not_found(format!("{name}: not found")))
    }

    pub fn get(&mut self, name: &str, key: &Row) -> Res<Option<Row>> {
        match self.store("get", name, json!({"key": key.wire()}), 0)? {
            Some(v) => Ok(Some(Row::from_wire(&v)?)),
            None => Ok(None),
        }
    }

    pub fn create(&mut self, name: &str, row: &Row) -> Res<()> {
        let v = self.store("create", name, json!({"row": row.wire()}), 1)?;
        Self::found(v, name).map(drop)
    }

    /// Sets fields on the row with key; only values that changed are logged.
    pub fn update(&mut self, name: &str, key: &Row, fields: &Row) -> Res<()> {
        let request = json!({"key": key.wire(), "fields": fields.wire()});
        let v = self.store("update", name, request, fields.0.len())?;
        Self::found(v, name).map(drop)
    }

    /// Removes the row for good, and its values from the history.
    pub fn purge(&mut self, name: &str, key: &Row) -> Res<()> {
        let v = self.store("purge", name, json!({"key": key.wire()}), 1)?;
        Self::found(v, name).map(drop)
    }

    /// Soft for tables with deleted_at.
    pub fn delete(&mut self, name: &str, key: &Row) -> Res<()> {
        let request = json!({"key": key.wire(), "deleted": self.ctx.deleted});
        let v = self.store("delete", name, request, 1)?;
        Self::found(v, name).map(drop)
    }
}

pub fn text(s: impl Into<String>) -> Val {
    Val::Text(s.into())
}

/// Text, or NULL when empty.
pub fn nullable(s: &str) -> Val {
    if s.is_empty() { Val::Null } else { text(s) }
}

/// A column as text; empty when NULL.
pub fn string(row: &Row, column: &str) -> String {
    match row.value(column) {
        Val::Text(s) => s,
        Val::Int(i) => i.to_string(),
        _ => String::new(),
    }
}

/// A column as a number; 0 when NULL.
pub fn int(row: &Row, column: &str) -> i64 {
    match row.value(column) {
        Val::Int(i) => i,
        Val::Real(f) => f as i64,
        _ => 0,
    }
}

/// A row, or a row's key, from columns and values.
pub fn row<const N: usize>(columns: [(&str, Val); N]) -> Row {
    let mut out = Row::default();
    for (c, v) in columns {
        out.set(c, v);
    }
    out
}

pub fn by_id(id: &str) -> Row {
    row([("id", text(id))])
}
