//go:build !js && !goindex

package sqldriver

import (
	"context"
	"database/sql"
	"errors"
	"path/filepath"
	"reflect"
	"strings"
	"testing"
	"time"
)

func open(t *testing.T, options string) *sql.DB {
	t.Helper()
	db, err := sql.Open("sqlite", filepath.Join(t.TempDir(), "x.db")+options)
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { db.Close() })
	return db
}

func must(t *testing.T, db *sql.DB, q string, args ...any) sql.Result {
	t.Helper()
	r, err := db.Exec(q, args...)
	if err != nil {
		t.Fatalf("%s: %v", q, err)
	}
	return r
}

func TestValuesRoundTrip(t *testing.T) {
	db := open(t, "")
	must(t, db, `CREATE TABLE a (n INTEGER PRIMARY KEY, v); CREATE INDEX av ON a(v); -- two statements
		`)
	in := []any{nil, int64(-1 << 62), 2.5, "", "a\x00é", []byte(nil), []byte{}, []byte{0, 1}, true}
	for _, v := range in {
		must(t, db, `INSERT INTO a (v) VALUES (?)`, v)
	}
	rows, err := db.Query(`SELECT v, typeof(v) FROM a ORDER BY n`)
	if err != nil {
		t.Fatal(err)
	}
	defer rows.Close()
	var got []any
	var types []string
	for rows.Next() {
		var v any
		var typ string
		if err := rows.Scan(&v, &typ); err != nil {
			t.Fatal(err)
		}
		got, types = append(got, v), append(types, typ)
	}
	want := []any{nil, int64(-1 << 62), 2.5, "", "a\x00é", nil, []byte{}, []byte{0, 1}, int64(1)}
	if b, ok := got[6].([]byte); !ok || len(b) != 0 {
		t.Errorf("empty blob: %#v", got[6])
	}
	want[6] = got[6]
	if !reflect.DeepEqual(got, want) {
		t.Errorf("got %#v", got)
	}
	if strings.Join(types, " ") != "null integer real text text null blob blob integer" {
		t.Errorf("types %v", types)
	}
}

func TestResultsArgumentsAndErrors(t *testing.T) {
	db := open(t, "?_pragma=foreign_keys(1)")
	must(t, db, `CREATE TABLE p (id INTEGER PRIMARY KEY, name TEXT UNIQUE); CREATE TABLE c (p REFERENCES p(id))`)
	r := must(t, db, `INSERT INTO p (name) VALUES (?), (?)`, "a", "b")
	id, _ := r.LastInsertId()
	n, _ := r.RowsAffected()
	if id != 2 || n != 2 {
		t.Errorf("id %d, rows %d", id, n)
	}
	var s string
	if err := db.QueryRow(`SELECT name FROM p WHERE id = :id AND name = ?2`, sql.Named("id", 2), "b").Scan(&s); err != nil || s != "b" {
		t.Errorf("named: %q %v", s, err)
	}
	for q, want := range map[string]string{
		`INSERT INTO p (name) VALUES ('a')`: "constraint failed: UNIQUE constraint failed: p.name (2067)",
		`INSERT INTO c VALUES (9)`:          "FOREIGN KEY constraint failed",
		`SELECT nosuch FROM p`:              "no such column: nosuch",
		`INSERT INTO p (name) VALUES (?)`:   "missing argument with index 1",
	} {
		if _, err := db.Exec(q); err == nil || !strings.Contains(err.Error(), want) {
			t.Errorf("%s: %v", q, err)
		}
	}
	// RETURNING runs the whole statement even when one row is read.
	if err := db.QueryRow(`INSERT INTO p (name) VALUES ('c'), ('d') RETURNING name`).Scan(&s); err != nil || s != "c" {
		t.Errorf("returning: %q %v", s, err)
	}
	var count int
	if err := db.QueryRow(`SELECT COUNT(*) FROM p`).Scan(&count); err != nil || count != 4 {
		t.Errorf("count %d %v", count, err)
	}
}

func TestScriptsWithComments(t *testing.T) {
	db := open(t, "")
	must(t, db, "CREATE TABLE a (n); -- one\nINSERT INTO a VALUES (1); /* two */ ;")
	var n int
	if err := db.QueryRow("INSERT INTO a VALUES (2); SELECT SUM(n) FROM a; -- the sum").Scan(&n); err != nil || n != 3 {
		t.Fatalf("%d %v", n, err)
	}
}

// More rows than one batch, and the same prepared statement run while its rows are being read.
func TestManyRowsAndNestedUse(t *testing.T) {
	db := open(t, "?_txlock=immediate")
	must(t, db, `CREATE TABLE a (n INTEGER)`)
	tx, err := db.Begin()
	if err != nil {
		t.Fatal(err)
	}
	defer tx.Rollback()
	ins, err := tx.Prepare(`INSERT INTO a VALUES (?)`)
	if err != nil {
		t.Fatal(err)
	}
	for i := range 1000 {
		if _, err := ins.Exec(i); err != nil {
			t.Fatal(err)
		}
	}
	sel, err := tx.Prepare(`SELECT n FROM a WHERE n >= ? ORDER BY n`)
	if err != nil {
		t.Fatal(err)
	}
	outer, err := sel.Query(0)
	if err != nil {
		t.Fatal(err)
	}
	defer outer.Close()
	seen := 0
	for outer.Next() {
		var n, first int
		if err := outer.Scan(&n); err != nil || n != seen {
			t.Fatalf("row %d: %d %v", seen, n, err)
		}
		if seen%300 == 0 {
			if err := sel.QueryRow(999).Scan(&first); err != nil || first != 999 {
				t.Fatalf("inner: %d %v", first, err)
			}
		}
		seen++
	}
	if err := outer.Err(); err != nil || seen != 1000 {
		t.Fatalf("%d rows, %v", seen, err)
	}
}

func TestCancel(t *testing.T) {
	db := open(t, "")
	db.SetMaxOpenConns(1)
	ctx, cancel := context.WithTimeout(context.Background(), 50*time.Millisecond)
	defer cancel()
	var n int
	err := db.QueryRowContext(ctx, `WITH RECURSIVE r(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM r) SELECT COUNT(*) FROM r`).Scan(&n)
	if !errors.Is(err, context.DeadlineExceeded) {
		t.Fatalf("%v", err)
	}
	// The connection still works.
	if err := db.QueryRow(`SELECT 1`).Scan(&n); err != nil {
		t.Fatal(err)
	}
}
