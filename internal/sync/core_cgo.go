//go:build !js

package sync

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
#include "sealed.h"
#include "glossacore_stamp.h" // written by scripts/build-core.sh
*/
import "C"

import (
	"errors"
	"unsafe"
)

// coreStamp puts the linked library's hash in this package, so a new library is a new build.
var coreStamp = C.GC_STAMP

func pointer(b []byte) *C.uint8_t {
	if len(b) == 0 {
		return nil
	}
	return (*C.uint8_t)(unsafe.Pointer(&b[0]))
}

// take copies a buffer the core made into Go memory and frees it.
func take(p *C.uint8_t, n C.size_t) []byte {
	defer C.gc_sealed_free(p, n)
	out := make([]byte, int(n))
	copy(out, unsafe.Slice((*byte)(unsafe.Pointer(p)), int(n)))
	return out
}

func coreSeal(key, nonce []byte, kind byte, device string, seq uint64, plain []byte) ([]byte, error) {
	dev := []byte(device)
	var n C.size_t
	p := C.gc_seal(pointer(key), pointer(nonce), C.uint8_t(kind), pointer(dev), C.size_t(len(dev)), C.uint64_t(seq),
		pointer(plain), C.size_t(len(plain)), &n)
	if p == nil {
		return nil, errors.New("sync: could not seal a file")
	}
	return take(p, n), nil
}

// coreOpen returns why the file was refused, or 0 and its text.
func coreOpen(key, data []byte, kind byte, device string, seq uint64) ([]byte, uint32) {
	dev := []byte(device)
	var n C.size_t
	var refused C.uint32_t
	p := C.gc_unseal(pointer(key), pointer(data), C.size_t(len(data)), C.uint8_t(kind), pointer(dev), C.size_t(len(dev)),
		C.uint64_t(seq), &n, &refused)
	if p == nil {
		return nil, uint32(refused)
	}
	return take(p, n), 0
}

func coreDeriveKey(password, salt []byte, time, memoryKiB, threads uint32) ([]byte, bool) {
	key := make([]byte, 32)
	ok := C.gc_derive_key(pointer(password), C.size_t(len(password)), pointer(salt), C.size_t(len(salt)),
		C.uint32_t(time), C.uint32_t(memoryKiB), C.uint32_t(threads), pointer(key))
	return key, bool(ok)
}

type coreTask struct{ t *C.gc_task }

func newCoreTask(spec, key, data []byte) (coreTask, bool) {
	t := C.gc_task_new(pointer(spec), C.size_t(len(spec)), pointer(key), pointer(data), C.size_t(len(data)))
	return coreTask{t}, t != nil
}

// step gives the task the answer to its last request and returns what it wants next.
func (c coreTask) step(status byte, body []byte) []byte {
	var n C.size_t
	p := C.gc_task_step(c.t, C.uint8_t(status), pointer(body), C.size_t(len(body)), &n)
	return take(p, n)
}

func (c coreTask) free() { C.gc_task_free(c.t) }
