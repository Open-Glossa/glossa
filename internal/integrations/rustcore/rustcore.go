//go:build !js

// Package rustcore is the link to the connections written in the Rust core (core/src/integrations):
// the system keychain, API.Bible and the Digital Bible Library.
package rustcore

/*
#cgo linux,!android,amd64 LDFLAGS: -L${SRCDIR}/../../../core/lib/linux_amd64
#cgo linux,!android,arm64 LDFLAGS: -L${SRCDIR}/../../../core/lib/linux_arm64
#cgo android,arm64 LDFLAGS: -L${SRCDIR}/../../../core/lib/android_arm64
#cgo android,amd64 LDFLAGS: -L${SRCDIR}/../../../core/lib/android_amd64
#cgo darwin,amd64 LDFLAGS: -L${SRCDIR}/../../../core/lib/darwin_amd64
#cgo darwin,arm64 LDFLAGS: -L${SRCDIR}/../../../core/lib/darwin_arm64
#cgo windows,amd64 LDFLAGS: -L${SRCDIR}/../../../core/lib/windows_amd64
#cgo LDFLAGS: -lglossacore
#cgo darwin LDFLAGS: -framework Security -framework CoreFoundation
#cgo linux,!android LDFLAGS: -lm -ldl -lpthread
#cgo android LDFLAGS: -lm -ldl
#cgo windows LDFLAGS: -lkernel32 -ladvapi32 -lntdll -luserenv -lws2_32 -ldbghelp -lsynchronization -lbcrypt
#cgo CFLAGS: -I${SRCDIR}/../../search
#include "glossacore_connections.h"
#include "glossacore_stamp.h" // written by scripts/build-core.sh
*/
import "C"

import (
	"context"
	"encoding/json"
	"errors"
	"runtime"
	"sync/atomic"
	"unsafe"

	"github.com/Perlsowisdom/glossa/internal/command"
)

// coreStamp puts the linked library's hash in this package, so a new library is a new build.
var coreStamp = C.GC_STAMP

// Core holds what lasts between calls (the API.Bible cache). It is safe to use from several
// goroutines.
type Core struct{ p *C.gc_connections }

// New makes one.
func New() *Core {
	c := &Core{C.gc_connections_new()}
	runtime.AddCleanup(c, func(p *C.gc_connections) { C.gc_connections_free(p) }, c.p)
	return c
}

// Call runs one request and reads its answer into out. It stops when ctx ends. A failure with a
// command error code comes back as a command.Error.
func (c *Core) Call(ctx context.Context, req map[string]any, out any) error {
	raw, err := json.Marshal(req)
	if err != nil {
		return err
	}
	creq := C.CString(string(raw))
	defer C.free(unsafe.Pointer(creq))
	// C memory, because Rust reads the flag while Go may set it.
	flag := (*C.int32_t)(C.calloc(1, C.sizeof_int32_t))
	defer C.free(unsafe.Pointer(flag))
	set := make(chan struct{})
	stop := context.AfterFunc(ctx, func() {
		atomic.StoreInt32((*int32)(unsafe.Pointer(flag)), 1)
		close(set)
	})
	defer func() {
		if !stop() {
			<-set // the flag is freed only once nothing will write it
		}
	}()
	r := C.gc_connections_call(c.p, creq, flag)
	runtime.KeepAlive(c)
	defer C.gc_free(r)
	var v struct {
		OK   json.RawMessage `json:"ok"`
		Err  string          `json:"err"`
		Code string          `json:"code"`
	}
	if err := json.Unmarshal([]byte(C.GoString(r)), &v); err != nil {
		return err
	}
	switch {
	case v.Err == "":
		if out == nil || len(v.OK) == 0 {
			return nil
		}
		return json.Unmarshal(v.OK, out)
	case ctx.Err() != nil:
		return ctx.Err()
	case v.Code != "":
		return command.Errorf(v.Code, "%s", v.Err)
	}
	return errors.New(v.Err)
}
