//go:build !js

package plugin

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
#include "engine.h"
#include "../search/glossacore_stamp.h" // written by scripts/build-core.sh

void glossaJSHost(uintptr_t data, int function, gc_js_call *call);
*/
import "C"

import (
	"encoding/json"
	"errors"
	"runtime/cgo"
	"sync"
	"time"
	"unsafe"
)

// coreStamp puts the linked library's hash in this package, so a new library is a new build.
var coreStamp = C.GC_STAMP

type rustEngine struct {
	host   jsHost
	handle cgo.Handle
	// crashed is a panic of the host function, which must not unwind through Rust: it is raised again
	// once the engine has returned.
	crashed any

	mu sync.Mutex // guards js against interrupt after close
	js *C.gc_js
}

// cText passes a Go string's bytes to Rust, which only reads them during the call.
func cText(s string) (*C.char, C.size_t) {
	return (*C.char)(unsafe.Pointer(unsafe.StringData(s))), C.size_t(len(s))
}

// newEngine makes a runtime. step is kept by the caller here, with interrupt.
func newEngine(host jsHost, spec jsSpec, _ time.Duration) (jsEngine, error) {
	raw, err := json.Marshal(spec)
	if err != nil {
		return nil, err
	}
	e := &rustEngine{host: host}
	e.handle = cgo.NewHandle(e)
	p, n := cText(string(raw))
	e.js = C.gc_js_new(C.gc_js_host(C.glossaJSHost), C.uintptr_t(e.handle), p, n)
	if e.js == nil {
		e.handle.Delete()
		return nil, errors.New("the plugin engine did not start")
	}
	return e, nil
}

//export glossaJSHost
func glossaJSHost(data C.uintptr_t, function C.int, call *C.gc_js_call) {
	e := cgo.Handle(data).Value().(*rustEngine)
	defer func() {
		switch p := recover().(type) {
		case nil:
		case *jsThrow:
			kind := C.int(resultThrow)
			if p.typeError {
				kind = resultTypeError
			}
			answer(call, kind, 0, p.jsFault)
		case rethrow:
			C.gc_js_result(call, resultRethrow, 0, nil, 0)
		default:
			e.crashed = p
			e.interrupt(true)
		}
	}()
	switch v := e.host(int(function), rustCall{call}).(type) {
	case nil:
	case jsPromise:
		C.gc_js_result(call, resultPromise, C.uint32_t(v), nil, 0)
	case jsRejected:
		answer(call, resultRejected, 0, jsFault(v))
	default:
		if !answer(call, resultValue, 0, v) {
			answer(call, resultThrow, 0, jsFault{Message: "That value cannot be used"})
		}
	}
}

func answer(call *C.gc_js_call, kind C.int, promise C.uint32_t, v any) bool {
	raw, err := json.Marshal(v)
	if err != nil {
		return false
	}
	p, n := cText(string(raw))
	C.gc_js_result(call, kind, promise, p, n)
	return true
}

// reply reads what running something gave back.
func (e *rustEngine) reply(s *C.char) jsRan {
	defer C.gc_free(s)
	if p := e.crashed; p != nil {
		e.crashed = nil
		panic(p)
	}
	return readRan(C.GoString(s))
}

func (e *rustEngine) load(filename, code string) jsRan {
	f, fn := cText(filename)
	c, cn := cText(code)
	return e.reply(C.gc_js_load(e.js, f, fn, c, cn))
}

func (e *rustEngine) call(name string, args []byte, number int) jsRan {
	p, n := cText(name)
	a, an := cText(string(args))
	return e.reply(C.gc_js_invoke(e.js, p, n, a, an, C.uint32_t(number)))
}

func (e *rustEngine) settle(promise int, ok bool, payload []byte) jsRan {
	p, n := cText(string(payload))
	good := C.int(0)
	if ok {
		good = 1
	}
	return e.reply(C.gc_js_settle(e.js, C.uint32_t(promise), good, p, n))
}

func (e *rustEngine) global(name string, function int) jsRan {
	p, n := cText(name)
	return e.reply(C.gc_js_global(e.js, p, n, C.int(function)))
}

func (e *rustEngine) interrupt(on bool) {
	e.mu.Lock()
	defer e.mu.Unlock()
	if e.js == nil {
		return
	}
	v := C.int(0)
	if on {
		v = 1
	}
	C.gc_js_interrupt(e.js, v)
}

func (e *rustEngine) close() {
	e.mu.Lock()
	js := e.js
	e.js = nil
	e.mu.Unlock()
	if js != nil {
		C.gc_js_free(js)
		e.handle.Delete()
	}
}

type rustCall struct{ c *C.gc_js_call }

func (c rustCall) Len() int { return int(C.gc_js_argc(c.c)) }

func (c rustCall) argType(i int) C.int { return C.gc_js_arg_type(c.c, C.size_t(i)) }

func (c rustCall) Undefined(i int) bool { return c.argType(i) == 0 }
func (c rustCall) Nullish(i int) bool   { return c.argType(i) < 2 }
func (c rustCall) Bool(i int) bool      { return C.gc_js_arg_truthy(c.c, C.size_t(i)) != 0 }

func (c rustCall) arg(i int, asString C.int) []byte {
	s := C.gc_js_arg(c.c, C.size_t(i), asString)
	if s == nil {
		panic(rethrow{})
	}
	defer C.gc_free(s)
	return []byte(C.GoString(s))
}

func (c rustCall) Str(i int) string {
	var s string
	_ = json.Unmarshal(c.arg(i, 1), &s)
	return s
}

func (c rustCall) JSON(i int) (json.RawMessage, error) { return c.arg(i, 0), nil }

// coreThemeFilter asks the core to check a stylesheet (core/src/theme.rs).
func coreThemeFilter(request []byte) string {
	p, n := cText(string(request))
	s := C.gc_theme_filter(p, n)
	defer C.gc_free(s)
	return C.GoString(s)
}

// corePluginCheck asks the core to check what a plugin declares or asks to show (core/src/manifest.rs).
func corePluginCheck(request []byte) string {
	p, n := cText(string(request))
	s := C.gc_plugin_check(p, n)
	defer C.gc_free(s)
	return C.GoString(s)
}

// corePluginUnzip asks the core to unpack a plugin's zip (core/src/unzip.rs).
func corePluginUnzip(zip []byte) []byte {
	var p *C.uint8_t
	if len(zip) > 0 {
		p = (*C.uint8_t)(unsafe.Pointer(&zip[0]))
	}
	var n C.size_t
	out := C.gc_plugin_unzip(p, C.size_t(len(zip)), &n)
	if out == nil {
		return nil
	}
	defer C.gc_sealed_free(out, n)
	return C.GoBytes(unsafe.Pointer(out), C.int(n))
}
