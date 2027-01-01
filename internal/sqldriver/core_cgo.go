//go:build !js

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
	"errors"
	"unsafe"
)

// coreStamp puts the linked library's hash in this package, so a new library is a new build.
var coreStamp = C.GC_STAMP

type (
	dbHandle   = *C.gc_db
	stmtHandle = *C.gc_stmt
)

var noStmt stmtHandle

// coreError takes the library's error message and frees it.
func coreError(msg *C.char) error {
	defer C.gc_free(msg)
	return errors.New(C.GoString(msg))
}

func pointer(b []byte) *C.uint8_t { return (*C.uint8_t)(unsafe.SliceData(b)) }

func coreOpen(path string) (dbHandle, error) {
	cpath := C.CString(path)
	defer C.free(unsafe.Pointer(cpath))
	var failed *C.char
	db := C.gc_db_open(cpath, &failed)
	if db == nil {
		return nil, coreError(failed)
	}
	return db, nil
}

func coreClose(db dbHandle)           { C.gc_db_close(db) }
func coreInterrupt(db dbHandle)       { C.gc_db_interrupt(db) }
func coreAutocommit(db dbHandle) bool { return C.gc_db_autocommit(db) != 0 }
func coreFinalize(s stmtHandle)       { C.gc_db_finalize(s) }
func coreReset(s stmtHandle)          { C.gc_db_reset(s) }

func corePrepare(db dbHandle, query string) (stmtHandle, error) {
	var failed *C.char
	s := C.gc_db_prepare(db, (*C.uint8_t)(unsafe.StringData(query)), C.size_t(len(query)), &failed)
	if s == nil {
		return nil, coreError(failed)
	}
	return s, nil
}

func coreExec(s stmtHandle, args []byte) (rowid, changes int64, err error) {
	var r, n C.int64_t
	if failed := C.gc_db_exec(s, pointer(args), C.size_t(len(args)), &r, &n); failed != nil {
		return 0, 0, coreError(failed)
	}
	return int64(r), int64(n), nil
}

// coreQuery and coreRows return the library's own memory, good until the next call on s.
func coreQuery(s stmtHandle, args []byte) ([]byte, error) {
	var p *C.uint8_t
	var n C.size_t
	if failed := C.gc_db_query(s, pointer(args), C.size_t(len(args)), &p, &n); failed != nil {
		return nil, coreError(failed)
	}
	return unsafe.Slice((*byte)(p), int(n)), nil
}

func coreRows(s stmtHandle) ([]byte, error) {
	var p *C.uint8_t
	var n C.size_t
	if failed := C.gc_db_rows(s, &p, &n); failed != nil {
		return nil, coreError(failed)
	}
	return unsafe.Slice((*byte)(p), int(n)), nil
}

func coreStore(db dbHandle, request []byte) string {
	reply := C.gc_store(db, pointer(request), C.size_t(len(request)))
	defer C.gc_free(reply)
	return C.GoString(reply)
}

var noDB dbHandle

func coreCommands() string {
	reply := C.gc_commands()
	defer C.gc_free(reply)
	return C.GoString(reply)
}

func coreCommand(db dbHandle, request []byte) string {
	reply := C.gc_command(db, pointer(request), C.size_t(len(request)))
	defer C.gc_free(reply)
	return C.GoString(reply)
}
