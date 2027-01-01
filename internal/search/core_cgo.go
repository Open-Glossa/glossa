//go:build !js

package search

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
#include "glossacore.h"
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
	indexHandle = *C.gc_index
	bookHandle  = *C.gc_book_t
)

var noBook bookHandle

// take copies and frees a reply from the core.
func take(r *C.char) string {
	defer C.gc_free(r)
	return C.GoString(r)
}

// cstring is C.CString with the function that frees it.
func cstring(s string) (*C.char, func()) {
	c := C.CString(s)
	return c, func() { C.free(unsafe.Pointer(c)) }
}

func coreOpenIndex(path, folderID string) (indexHandle, error) {
	cpath, freePath := cstring(path)
	defer freePath()
	cfolder, freeFolder := cstring(folderID)
	defer freeFolder()
	var failed *C.char
	p := C.gc_open(cpath, cfolder, &failed)
	if p == nil {
		var v struct{}
		if err := decode(take(failed), &v); err != nil {
			return nil, err
		}
		return nil, errors.New("cannot open")
	}
	return p, nil
}

func coreCloseIndex(p indexHandle) { C.gc_close(p) }
func coreFreeBook(b bookHandle)    { C.gc_free_book(b) }

func coreReadBook(path, format string) (reply string, b bookHandle) {
	cpath, freePath := cstring(path)
	defer freePath()
	cformat, freeFormat := cstring(format)
	defer freeFormat()
	reply = take(C.gc_read_book(cpath, cformat, &b))
	return reply, b
}

func coreBook(sections string) (reply string, b bookHandle) {
	c, free := cstring(sections)
	defer free()
	reply = take(C.gc_book(c, &b))
	return reply, b
}

func coreSections(path, format string) string {
	cpath, freePath := cstring(path)
	defer freePath()
	cformat, freeFormat := cstring(format)
	defer freeFormat()
	return take(C.gc_sections(cpath, cformat))
}

func coreCall(p indexHandle, request string, b bookHandle) string {
	c, free := cstring(request)
	defer free()
	return take(C.gc_call(p, c, b))
}
