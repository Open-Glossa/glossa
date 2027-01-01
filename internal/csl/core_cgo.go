//go:build !js

package csl

/*
#cgo linux,!android,amd64 LDFLAGS: -L${SRCDIR}/../../core/lib/linux_amd64
#cgo linux,!android,arm64 LDFLAGS: -L${SRCDIR}/../../core/lib/linux_arm64
#cgo android,arm64 LDFLAGS: -L${SRCDIR}/../../core/lib/android_arm64
#cgo android,amd64 LDFLAGS: -L${SRCDIR}/../../core/lib/android_amd64
#cgo darwin,amd64 LDFLAGS: -L${SRCDIR}/../../core/lib/darwin_amd64
#cgo darwin,arm64 LDFLAGS: -L${SRCDIR}/../../core/lib/darwin_arm64
#cgo windows,amd64 LDFLAGS: -L${SRCDIR}/../../core/lib/windows_amd64
#cgo LDFLAGS: -lglossacore
#cgo linux,!android LDFLAGS: -lm -ldl -lpthread
#cgo android LDFLAGS: -lm -ldl
#cgo darwin LDFLAGS: -framework Security -framework CoreFoundation
#cgo windows LDFLAGS: -lkernel32 -lntdll -luserenv -lws2_32 -ldbghelp -lsynchronization -lbcrypt
#include <stdlib.h>
#include "glossacsl.h"
#include "../search/glossacore_stamp.h" // written by scripts/build-core.sh
*/
import "C"

import "unsafe"

// coreStamp puts the linked library's hash in this package, so a new library is a new build.
var coreStamp = C.GC_STAMP

// coreCSL sends a request to the Rust formatter and returns its reply.
func coreCSL(request string) string {
	c := C.CString(request)
	defer C.free(unsafe.Pointer(c))
	r := C.gc_csl(c)
	defer C.gc_free(r)
	return C.GoString(r)
}
