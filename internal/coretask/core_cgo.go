//go:build !js

package coretask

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
#include "task.h"
#include "glossacore_stamp.h" // written by scripts/build-core.sh
*/
import "C"

import "unsafe"

// coreStamp puts the linked library's hash in this package, so a new library is a new build.
var coreStamp = C.GC_STAMP

func pointer(b []byte) *C.uint8_t {
	if len(b) == 0 {
		return nil
	}
	return (*C.uint8_t)(unsafe.Pointer(&b[0]))
}

type task struct{ t *C.gc_task }

func newTask(spec, key, data []byte) (task, bool) {
	t := C.gc_task_new(pointer(spec), C.size_t(len(spec)), pointer(key), pointer(data), C.size_t(len(data)))
	return task{t}, t != nil
}

// step gives the task the answer to its last request and returns what it wants next.
func (k task) step(status byte, body []byte) []byte {
	var n C.size_t
	p := C.gc_task_step(k.t, C.uint8_t(status), pointer(body), C.size_t(len(body)), &n)
	defer C.gc_sealed_free(p, n)
	out := make([]byte, int(n))
	copy(out, unsafe.Slice((*byte)(unsafe.Pointer(p)), int(n)))
	return out
}

func (k task) free() { C.gc_task_free(k.t) }

// canceller gives a function that stops a request the task is making, from any goroutine, and one that lets go of it.
func (k task) canceller() (cancel, release func()) {
	c := C.gc_task_canceller(k.t)
	return func() { C.gc_task_cancel(c) }, func() { C.gc_task_canceller_free(c) }
}
