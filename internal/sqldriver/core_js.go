package sqldriver

import (
	"encoding/binary"
	"strings"
	"time"

	"github.com/Perlsowisdom/glossa/internal/webcore"
)

type (
	dbHandle   = int
	stmtHandle = int
)

const noStmt stmtHandle = 0

// busyFor is how long a statement waits for another connection's lock. The core cannot wait itself:
// it would keep the one thread from the connection that holds the lock.
const busyFor = 5 * time.Second

func waiting(f func() error) error {
	stop := time.Now().Add(busyFor)
	for {
		err := f()
		if err == nil || !strings.Contains(err.Error(), "database is locked") || time.Now().After(stop) {
			return err
		}
		time.Sleep(5 * time.Millisecond)
	}
}

func coreOpen(path string) (dbHandle, error) {
	var m webcore.Memory
	defer m.Free()
	failed := m.Alloc(4)
	db := webcore.Call("gc_db_open", m.String(path), failed)
	if db == 0 {
		return 0, webcore.Error(webcore.Pointer(failed))
	}
	return db, nil
}

func coreClose(db dbHandle)           { webcore.Call("gc_db_close", db) }
func coreInterrupt(db dbHandle)       { webcore.Call("gc_db_interrupt", db) }
func coreAutocommit(db dbHandle) bool { return webcore.Call("gc_db_autocommit", db) != 0 }
func coreFinalize(s stmtHandle)       { webcore.Call("gc_db_finalize", s) }
func coreReset(s stmtHandle)          { webcore.Call("gc_db_reset", s) }

func corePrepare(db dbHandle, query string) (s stmtHandle, err error) {
	err = waiting(func() error {
		var m webcore.Memory
		defer m.Free()
		failed := m.Alloc(4)
		if s = webcore.Call("gc_db_prepare", db, m.Bytes([]byte(query)), len(query), failed); s == 0 {
			return webcore.Error(webcore.Pointer(failed))
		}
		return nil
	})
	return s, err
}

func coreExec(s stmtHandle, args []byte) (rowid, changes int64, err error) {
	err = waiting(func() error {
		var m webcore.Memory
		defer m.Free()
		out := m.Alloc(16)
		if failed := webcore.Call("gc_db_exec", s, m.Bytes(args), len(args), out, out+8); failed != 0 {
			return webcore.Error(failed)
		}
		b := webcore.Read(out, 16)
		rowid, changes = int64(binary.LittleEndian.Uint64(b)), int64(binary.LittleEndian.Uint64(b[8:]))
		return nil
	})
	return rowid, changes, err
}

func coreQuery(s stmtHandle, args []byte) (head []byte, err error) {
	err = waiting(func() error {
		var m webcore.Memory
		defer m.Free()
		out := m.Alloc(8)
		if failed := webcore.Call("gc_db_query", s, m.Bytes(args), len(args), out, out+4); failed != 0 {
			return webcore.Error(failed)
		}
		head = webcore.Read(webcore.Pointer(out), webcore.Pointer(out+4))
		return nil
	})
	return head, err
}

func coreRows(s stmtHandle) ([]byte, error) {
	var m webcore.Memory
	defer m.Free()
	out := m.Alloc(8)
	if failed := webcore.Call("gc_db_rows", s, out, out+4); failed != 0 {
		return nil, webcore.Error(failed)
	}
	return webcore.Read(webcore.Pointer(out), webcore.Pointer(out+4)), nil
}

func coreStore(db dbHandle, request []byte) string {
	var m webcore.Memory
	defer m.Free()
	return webcore.Take(webcore.Call("gc_store", db, m.Bytes(request), len(request)))
}

var noDB dbHandle

func coreCommands() string { return webcore.Take(webcore.Call("gc_commands")) }

func coreCommand(db dbHandle, request []byte) string {
	var m webcore.Memory
	defer m.Free()
	return webcore.Take(webcore.Call("gc_command", db, m.Bytes(request), len(request)))
}
