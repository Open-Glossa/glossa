//! library.db: the Go app's migrations, and every write logged in `changes` as internal/store does.
use crate::migrations::MIGRATIONS;
use crate::util::*;
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params, params_from_iter, types::Value};
use std::path::Path;
use std::sync::{Mutex, MutexGuard};

pub type Row = Vec<(&'static str, Value)>;

pub struct Store { conn: Mutex<Connection>, clock: Clock }

impl Store {
    pub fn open(dir: &Path) -> Res<Store> {
        std::fs::create_dir_all(dir)?;
        let conn = Connection::open(dir.join("library.db"))?;
        conn.execute_batch("PRAGMA foreign_keys=1; PRAGMA journal_mode=WAL; PRAGMA busy_timeout=5000;")?;
        conn.execute_batch("CREATE TABLE IF NOT EXISTS schema_migrations (version INTEGER PRIMARY KEY, applied_at INTEGER NOT NULL)")?;
        for (n, sql) in MIGRATIONS {
            let done: Option<i64> = conn.query_row("SELECT 1 FROM schema_migrations WHERE version = ?", [n], |r| r.get(0)).optional()?;
            if done.is_none() {
                conn.execute_batch(&format!("BEGIN; {sql}\n; INSERT INTO schema_migrations VALUES ({n}, {}); PRAGMA user_version = {n}; COMMIT;", now()))?;
            }
        }
        let device: Option<String> = conn.query_row("SELECT value_json FROM settings WHERE key = 'device_id'", [], |r| r.get(0)).optional()?;
        let device = match device {
            Some(j) => serde_json::from_str(&j)?,
            None => {
                let id = new_id();
                conn.execute("INSERT INTO devices (id, name, created_at) VALUES (?, 'rust-trial', ?)", params![id, now()])?;
                conn.execute("INSERT INTO settings (key, value_json) VALUES ('device_id', ?)", [serde_json::to_string(&id)?])?;
                id
            }
        };
        Ok(Store { conn: Mutex::new(conn), clock: Clock::new(device) })
    }

    pub fn conn(&self) -> MutexGuard<'_, Connection> { self.conn.lock().unwrap() }

    /// Runs f in one transaction made by command.
    pub fn write<T>(&self, command: &str, f: impl FnOnce(&Tx) -> Res<T>) -> Res<T> {
        let mut conn = self.conn();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let out = f(&Tx { tx: &tx, clock: &self.clock, command })?;
        tx.commit()?;
        Ok(out)
    }
}

pub struct Tx<'a> { pub tx: &'a Transaction<'a>, clock: &'a Clock, command: &'a str }

pub fn json_value(v: &Value) -> serde_json::Value {
    match v {
        Value::Null => serde_json::Value::Null,
        Value::Integer(i) => (*i).into(),
        Value::Real(f) => (*f).into(),
        Value::Text(s) => s.clone().into(),
        Value::Blob(b) => b.clone().into(),
    }
}

impl Tx<'_> {
    /// Inserts a row and logs it with every column, defaults included.
    pub fn create(&self, table: &str, key: &[&str], row: Row) -> Res<()> {
        let cols: Vec<&str> = row.iter().map(|c| c.0).collect();
        let marks = vec!["?"; cols.len()].join(", ");
        let sql = format!("INSERT INTO {table} ({}) VALUES ({marks}) RETURNING *", cols.join(", "));
        let mut stmt = self.tx.prepare_cached(&sql)?;
        let names: Vec<String> = stmt.column_names().iter().map(|s| s.to_string()).collect();
        let full = stmt.query_row(params_from_iter(row.iter().map(|c| &c.1)), |r| {
            let mut m = serde_json::Map::new();
            for (i, n) in names.iter().enumerate() {
                m.insert(n.clone(), json_value(&r.get::<_, Value>(i)?));
            }
            Ok(m)
        })?;
        let id = if key == ["id"] {
            full["id"].as_str().unwrap_or_default().to_string()
        } else {
            serde_json::to_string(&key.iter().map(|k| full[*k].clone()).collect::<Vec<_>>())?
        };
        self.log(table, &id, "create", None, None, Some(serde_json::to_string(&full)?))
    }

    /// Sets one field of the row with this id, logging it if the value changed.
    pub fn update(&self, table: &str, id: &str, field: &str, value: Value) -> Res<()> {
        let before: Value = self.tx.query_row(&format!("SELECT {field} FROM {table} WHERE id = ?"), [id], |r| r.get(0))?;
        if before == value { return Ok(()) }
        self.tx.execute(&format!("UPDATE {table} SET {field} = ? WHERE id = ?"), params![value, id])?;
        self.log(table, id, "update", Some(field), Some(json_value(&before).to_string()), Some(json_value(&value).to_string()))
    }

    fn log(&self, table: &str, id: &str, op: &str, field: Option<&str>, before: Option<String>, after: Option<String>) -> Res<()> {
        self.tx.prepare_cached("INSERT INTO changes (id, device_id, hlc, command, object_type, object_id, op, field, before_json, after_json, created_at) VALUES (?,?,?,?,?,?,?,?,?,?,?)")?
            .execute(params![new_id(), self.clock.device, self.clock.now(), self.command, table, id, op, field, before, after, now()])?;
        Ok(())
    }
}
