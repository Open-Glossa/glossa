//go:build !js && !goindex

package sqldriver

/*
#cgo linux,!android,amd64 LDFLAGS: -L${SRCDIR}/../../core/lib/linux_amd64
#cgo linux,!android,arm64 LDFLAGS: -L${SRCDIR}/../../core/lib/linux_arm64
#cgo android,arm64 LDFLAGS: -L${SRCDIR}/../../core/lib/android_arm64
#cgo android,amd64 LDFLAGS: -L${SRCDIR}/../../core/lib/android_amd64
#cgo darwin,amd64 LDFLAGS: -L${SRCDIR}/../../core/lib/darwin_amd64
#cgo darwin,arm64 LDFLAGS: -L${SRCDIR}/../../core/lib/darwin_arm64
#cgo windows,amd64 LDFLAGS: -L${SRCDIR}/../../core/lib/windows_amd64
#cgo LDFLAGS: -lglossacore
#cgo darwin LDFLAGS: -framework Security -framework CoreFoundation
#cgo linux,!android LDFLAGS: -lm -ldl -lpthread
#cgo android LDFLAGS: -lm -ldl
#cgo windows LDFLAGS: -lkernel32 -lntdll -luserenv -lws2_32 -ldbghelp -lsynchronization -lbcrypt
#include <stdlib.h>
#include "glossadb.h"
#include "glossacore_stamp.h" // written by scripts/build-core.sh
*/
import "C"

import (
	"context"
	"database/sql"
	"database/sql/driver"
	"encoding/binary"
	"errors"
	"fmt"
	"io"
	"math"
	"net/url"
	"slices"
	"strings"
	"time"
	"unsafe"
)

// coreStamp puts the linked library's hash in this package, so a new library is a new build.
var coreStamp = C.GC_STAMP

func init() { sql.Register("sqlite", rustDriver{}) }

type rustDriver struct{}

// Open takes the data source names Glossa wrote for modernc.org/sqlite: a path or "file:" URI, then
// _pragma=name(value), run on the new connection, and _txlock, how transactions begin.
func (rustDriver) Open(name string) (driver.Conn, error) {
	path, options, _ := strings.Cut(name, "?")
	if strings.HasPrefix(name, "file:") {
		path = name // SQLite reads mode=ro and the like itself
	}
	q, err := url.ParseQuery(options)
	if err != nil {
		return nil, err
	}
	cpath := C.CString(path)
	defer C.free(unsafe.Pointer(cpath))
	var failed *C.char
	db := C.gc_db_open(cpath, &failed)
	if db == nil {
		return nil, coreError(failed)
	}
	c := &conn{db: db, begin: "begin"}
	if mode := q.Get("_txlock"); mode != "" {
		c.begin = "begin " + mode
	}
	pragmas := q["_pragma"]
	// The wait for a lock is set first, so that the other pragmas can wait.
	slices.SortStableFunc(pragmas, func(a, b string) int {
		rank := func(s string) int {
			if strings.HasPrefix(s, "busy_timeout") {
				return 0
			}
			return 1
		}
		return rank(a) - rank(b)
	})
	for _, p := range pragmas {
		if err := c.exec("pragma " + p); err != nil {
			c.Close()
			return nil, err
		}
	}
	return c, nil
}

// coreError takes the library's error message and frees it.
func coreError(msg *C.char) error {
	defer C.gc_free(msg)
	return errors.New(C.GoString(msg))
}

type conn struct {
	db    *C.gc_db
	begin string
}

func (c *conn) Close() error {
	C.gc_db_close(c.db)
	c.db = nil
	return nil
}

func (c *conn) prepare(query string) (*stmt, error) {
	p := unsafe.StringData(query)
	var failed *C.char
	s := C.gc_db_prepare(c.db, (*C.uint8_t)(p), C.size_t(len(query)), &failed)
	if s == nil {
		return nil, coreError(failed)
	}
	return &stmt{c: c, s: s, text: query}, nil
}

func (c *conn) Prepare(query string) (driver.Stmt, error) { return c.prepare(query) }

// interruptOnDone stops the running statement if ctx ends. The returned function ends the watch, and
// waits for an interrupt under way so that it cannot reach a later statement.
func (c *conn) interruptOnDone(ctx context.Context) func() {
	if ctx.Done() == nil {
		return func() {}
	}
	ran := make(chan struct{})
	stop := context.AfterFunc(ctx, func() {
		C.gc_db_interrupt(c.db)
		close(ran)
	})
	return func() {
		if !stop() {
			<-ran
		}
	}
}

// run calls f unless ctx has ended, and reports ctx's error for a statement it stopped.
func (c *conn) run(ctx context.Context, f func() error) error {
	if err := ctx.Err(); err != nil {
		return err
	}
	done := c.interruptOnDone(ctx)
	err := f()
	done()
	if err != nil && ctx.Err() != nil {
		return ctx.Err()
	}
	return err
}

// exec runs a statement of the driver's own (pragma, begin, commit).
func (c *conn) exec(query string) error {
	s, err := c.prepare(query)
	if err != nil {
		return err
	}
	defer s.Close()
	_, err = s.exec(nil)
	return err
}

func (c *conn) ExecContext(ctx context.Context, query string, args []driver.NamedValue) (r driver.Result, err error) {
	err = c.run(ctx, func() error {
		s, err := c.prepare(query)
		if err != nil {
			return err
		}
		defer s.Close()
		r, err = s.exec(args)
		return err
	})
	return r, err
}

func (c *conn) QueryContext(ctx context.Context, query string, args []driver.NamedValue) (driver.Rows, error) {
	s, err := c.prepare(query)
	if err != nil {
		return nil, err
	}
	r, err := s.query(ctx, args)
	if err != nil {
		s.Close()
		return nil, err
	}
	r.own = true
	return r, nil
}

func (c *conn) BeginTx(ctx context.Context, opts driver.TxOptions) (driver.Tx, error) {
	begin := c.begin
	if opts.ReadOnly {
		begin = "begin"
	}
	if err := c.run(ctx, func() error { return c.exec(begin) }); err != nil {
		return nil, err
	}
	return tx{c}, nil
}

func (c *conn) Begin() (driver.Tx, error) { return c.BeginTx(context.Background(), driver.TxOptions{}) }

type tx struct{ c *conn }

// Commit leaves no transaction open, even when it fails.
func (t tx) Commit() error {
	err := t.c.exec("commit")
	if err != nil && C.gc_db_autocommit(t.c.db) == 0 {
		t.c.exec("rollback")
	}
	return err
}

func (t tx) Rollback() error { return t.c.exec("rollback") }

type stmt struct {
	c    *conn
	s    *C.gc_stmt
	text string
	busy bool // rows are being read from it
}

// spare returns s, or while its rows are being read a second statement like it, so that running it
// again does not end those rows.
func (s *stmt) spare() (use *stmt, done func(), err error) {
	if !s.busy {
		return s, func() {}, nil
	}
	if use, err = s.c.prepare(s.text); err != nil {
		return nil, nil, err
	}
	return use, func() { use.Close() }, nil
}

func (s *stmt) Close() error {
	if s.s != nil {
		C.gc_db_finalize(s.s)
		s.s = nil
	}
	return nil
}

func (s *stmt) NumInput() int { return -1 }

type result struct{ rowid, changes int64 }

func (r result) LastInsertId() (int64, error) { return r.rowid, nil }
func (r result) RowsAffected() (int64, error) { return r.changes, nil }

// encode writes arguments as core/src/db.rs reads them.
func encode(args []driver.NamedValue) ([]byte, error) {
	if len(args) == 0 {
		return nil, nil
	}
	le := binary.LittleEndian
	b := le.AppendUint32(make([]byte, 0, 32*len(args)), uint32(len(args)))
	bytes := func(tag byte, n int) { b = le.AppendUint32(append(b, tag), uint32(n)) }
	for _, a := range args {
		b = append(le.AppendUint16(b, uint16(len(a.Name))), a.Name...)
		switch v := a.Value.(type) {
		case nil:
			b = append(b, 0)
		case int64:
			b = le.AppendUint64(append(b, 1), uint64(v))
		case bool:
			n := uint64(0)
			if v {
				n = 1
			}
			b = le.AppendUint64(append(b, 1), n)
		case float64:
			b = le.AppendUint64(append(b, 2), math.Float64bits(v))
		case string:
			bytes(3, len(v))
			b = append(b, v...)
		case []byte:
			if v == nil {
				b = append(b, 0)
				continue
			}
			bytes(4, len(v))
			b = append(b, v...)
		case time.Time:
			t := v.String()
			bytes(3, len(t))
			b = append(b, t...)
		default:
			return nil, fmt.Errorf("sqlite: invalid driver.Value type %T", v)
		}
	}
	return b, nil
}

func pointer(b []byte) *C.uint8_t { return (*C.uint8_t)(unsafe.SliceData(b)) }

func (s *stmt) exec(args []driver.NamedValue) (driver.Result, error) {
	s, done, err := s.spare()
	if err != nil {
		return nil, err
	}
	defer done()
	b, err := encode(args)
	if err != nil {
		return nil, err
	}
	var rowid, changes C.int64_t
	if failed := C.gc_db_exec(s.s, pointer(b), C.size_t(len(b)), &rowid, &changes); failed != nil {
		return nil, coreError(failed)
	}
	return result{int64(rowid), int64(changes)}, nil
}

func (s *stmt) ExecContext(ctx context.Context, args []driver.NamedValue) (r driver.Result, err error) {
	err = s.c.run(ctx, func() error {
		r, err = s.exec(args)
		return err
	})
	return r, err
}

func (s *stmt) Exec(args []driver.Value) (driver.Result, error) { return s.exec(named(args)) }

func named(args []driver.Value) []driver.NamedValue {
	out := make([]driver.NamedValue, len(args))
	for i, v := range args {
		out[i] = driver.NamedValue{Ordinal: i + 1, Value: v}
	}
	return out
}

func (s *stmt) query(ctx context.Context, args []driver.NamedValue) (*rows, error) {
	b, err := encode(args)
	if err != nil {
		return nil, err
	}
	s, done, err := s.spare()
	if err != nil {
		return nil, err
	}
	r := &rows{s: s, ctx: ctx}
	err = s.c.run(ctx, func() error {
		var p *C.uint8_t
		var n C.size_t
		if failed := C.gc_db_query(s.s, pointer(b), C.size_t(len(b)), &p, &n); failed != nil {
			return coreError(failed)
		}
		head := unsafe.Slice((*byte)(p), int(n))
		count := int(binary.LittleEndian.Uint32(head))
		head = head[4:]
		for range count {
			l := int(binary.LittleEndian.Uint32(head))
			r.columns = append(r.columns, string(head[4:4+l]))
			head = head[4+l:]
		}
		// Read the first rows now: a statement that fails says so here, and one that changes
		// rows (with RETURNING) has run even if no row is read.
		return r.fill()
	})
	if err != nil {
		C.gc_db_reset(s.s)
		done()
		return nil, err
	}
	s.busy, r.done = true, done
	return r, nil
}

func (s *stmt) QueryContext(ctx context.Context, args []driver.NamedValue) (driver.Rows, error) {
	return s.query(ctx, args)
}

func (s *stmt) Query(args []driver.Value) (driver.Rows, error) {
	return s.query(context.Background(), named(args))
}

type rows struct {
	s       *stmt
	ctx     context.Context
	columns []string
	buf     []byte // the rows not yet returned, copied from the library
	left    int
	end     bool
	own     bool   // closes the statement too
	done    func() // closes a spare statement
}

// fill reads the next rows.
func (r *rows) fill() error {
	var p *C.uint8_t
	var n C.size_t
	if failed := C.gc_db_rows(r.s.s, &p, &n); failed != nil {
		return coreError(failed)
	}
	all := unsafe.Slice((*byte)(p), int(n))
	r.left = int(binary.LittleEndian.Uint32(all))
	r.buf = append(r.buf[:0], all[4:]...)
	r.end = r.left == 0
	return nil
}

func (r *rows) Columns() []string { return r.columns }

func (r *rows) Close() error {
	if r.s.s == nil {
		return nil
	}
	r.s.busy = false
	C.gc_db_reset(r.s.s)
	r.done()
	if r.own {
		return r.s.Close()
	}
	return nil
}

func (r *rows) Next(dest []driver.Value) error {
	if r.left == 0 && !r.end {
		if err := r.s.c.run(r.ctx, r.fill); err != nil {
			return err
		}
	}
	if r.left == 0 {
		return io.EOF
	}
	r.left--
	le := binary.LittleEndian
	for i := range dest {
		tag := r.buf[0]
		r.buf = r.buf[1:]
		switch tag {
		case 1:
			dest[i] = int64(le.Uint64(r.buf))
			r.buf = r.buf[8:]
		case 2:
			dest[i] = math.Float64frombits(le.Uint64(r.buf))
			r.buf = r.buf[8:]
		case 3, 4:
			n := int(le.Uint32(r.buf))
			v := r.buf[4 : 4+n]
			r.buf = r.buf[4+n:]
			if tag == 3 {
				dest[i] = string(v)
			} else if n == 0 {
				dest[i] = []byte(nil)
			} else {
				dest[i] = slices.Clone(v)
			}
		default:
			dest[i] = nil
		}
	}
	return nil
}
