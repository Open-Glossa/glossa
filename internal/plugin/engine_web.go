//go:build js

package plugin

// The web version's engine is the same Rust code, in the core's WebAssembly module, of which every plugin
// gets an instance of its own (frontend/src/web/core.ts): a plugin that crashes it loses only that.
// The module calls back into Go through globalThis.glossaJSHost, which the page's worker gives it as an
// import (frontend/src/web/core.ts). The browser has one thread, so the engine keeps the time limit on
// running JavaScript itself.

import (
	"encoding/json"
	"errors"
	"sync"
	"syscall/js"
	"time"

	"github.com/Perlsowisdom/glossa/internal/webcore"
)

type webEngine struct {
	host jsHost
	id   int
	mod  js.Value // the instance of the core that is this engine's
	js   int      // the engine, in the instance's memory
	lost bool     // the instance trapped
	// crashed is a panic of the host function, which must not unwind through the core: it is raised
	// again once the engine has returned.
	crashed any
}

// The engines by the number the core calls back with.
var (
	webMu      sync.Mutex
	webEngines = map[int]*webEngine{}
	webLast    int
	webOnce    sync.Once
)

// webHost answers the core. It runs while the goroutine that called the engine waits for it, so it must
// not block.
func webHost(_ js.Value, args []js.Value) any {
	webMu.Lock()
	e := webEngines[args[0].Int()]
	webMu.Unlock()
	if e != nil {
		e.answerCall(args[1].Int(), webCall{e, args[2].Int()})
	}
	return nil
}

func newEngine(host jsHost, spec jsSpec, step time.Duration) (jsEngine, error) {
	webOnce.Do(func() { js.Global().Set("glossaJSHost", js.FuncOf(webHost)) })
	spec.StepMS = step.Milliseconds()
	raw, err := json.Marshal(spec)
	if err != nil {
		return nil, err
	}
	e := &webEngine{host: host, mod: js.Global().Get("glossaCore").Call("engine")}
	webMu.Lock()
	webLast++
	e.id = webLast
	webEngines[e.id] = e
	webMu.Unlock()
	var m memory
	defer m.free()
	if e.js = e.export("gc_js_new_web", e.id, m.bytes(e, raw), len(raw)); e.js == 0 {
		e.close()
		return nil, errors.New("the plugin engine did not start")
	}
	return e, nil
}

func (e *webEngine) answerCall(function int, call webCall) {
	defer func() {
		switch p := recover().(type) {
		case nil:
		case *jsThrow:
			kind := resultThrow
			if p.typeError {
				kind = resultTypeError
			}
			call.answer(kind, 0, p.jsFault)
		case rethrow:
			e.export("gc_js_result", call.c, resultRethrow, 0, 0, 0)
		default:
			e.crashed = p
			e.interrupt(true)
		}
	}()
	switch v := e.host(function, call).(type) {
	case nil:
	case jsPromise:
		e.export("gc_js_result", call.c, resultPromise, int(v), 0, 0)
	case jsRejected:
		call.answer(resultRejected, 0, jsFault(v))
	default:
		if !call.answer(resultValue, 0, v) {
			call.answer(resultThrow, 0, jsFault{Message: "That value cannot be used"})
		}
	}
}

// reply reads what running something gave back.
func (e *webEngine) reply(p int) jsRan {
	var s string
	if p != 0 {
		s = string(e.take(p))
	}
	if p := e.crashed; p != nil {
		e.crashed = nil
		panic(p)
	}
	if e.lost {
		return jsRan{Lost: true}
	}
	return readRan(s)
}

func (e *webEngine) load(filename, code string) jsRan {
	var m memory
	defer m.free()
	return e.reply(e.export("gc_js_load", e.js, m.bytes(e, []byte(filename)), len(filename), m.bytes(e, []byte(code)), len(code)))
}

func (e *webEngine) call(name string, args []byte, number int) jsRan {
	var m memory
	defer m.free()
	return e.reply(e.export("gc_js_invoke", e.js, m.bytes(e, []byte(name)), len(name), m.bytes(e, args), len(args), number))
}

func (e *webEngine) settle(promise int, ok bool, payload []byte) jsRan {
	var m memory
	defer m.free()
	good := 0
	if ok {
		good = 1
	}
	return e.reply(e.export("gc_js_settle", e.js, promise, good, m.bytes(e, payload), len(payload)))
}

func (e *webEngine) global(name string, function int) jsRan {
	var m memory
	defer m.free()
	return e.reply(e.export("gc_js_global", e.js, m.bytes(e, []byte(name)), len(name), function))
}

func (e *webEngine) interrupt(on bool) {
	if e.js == 0 {
		return
	}
	v := 0
	if on {
		v = 1
	}
	e.export("gc_js_interrupt", e.js, v)
}

func (e *webEngine) close() {
	if e.js != 0 {
		e.export("gc_js_free", e.js)
		e.js = 0
	}
	webMu.Lock()
	delete(webEngines, e.id)
	webMu.Unlock()
}

// export calls one of the instance's functions. A function that returns nothing gives 0. One that traps
// loses the instance, and every later call gives 0.
func (e *webEngine) export(name string, args ...any) (out int) {
	if e.lost {
		return 0
	}
	defer func() {
		if p := recover(); p != nil {
			if _, ok := p.(js.Error); !ok {
				panic(p)
			}
			e.lost, out = true, 0
		}
	}()
	if v := e.mod.Get("exports").Call(name, args...); v.Type() == js.TypeNumber {
		return v.Int()
	}
	return 0
}

// take reads a string the instance made and frees it.
func (e *webEngine) take(p int) []byte {
	s := e.mod.Call("string", p).String()
	e.export("gc_free", p)
	return []byte(s)
}

// memory is memory in an instance for one call's arguments.
type memory struct {
	e    *webEngine
	held [][2]int
}

// bytes copies b into the instance's memory.
func (m *memory) bytes(e *webEngine, b []byte) int {
	m.e = e
	n := max(len(b), 1)
	p := e.export("gc_alloc", n)
	if p != 0 {
		m.held = append(m.held, [2]int{p, n})
		js.CopyBytesToJS(e.mod.Call("bytes", p, len(b)), b)
	}
	return p
}

func (m *memory) free() {
	for _, a := range m.held {
		m.e.export("gc_dealloc", a[0], a[1])
	}
}

type webCall struct {
	e *webEngine
	c int
}

func (c webCall) answer(kind, promise int, v any) bool {
	raw, err := json.Marshal(v)
	if err != nil {
		return false
	}
	var m memory
	defer m.free()
	c.e.export("gc_js_result", c.c, kind, promise, m.bytes(c.e, raw), len(raw))
	return true
}

func (c webCall) Len() int { return c.e.export("gc_js_argc", c.c) }

func (c webCall) argType(i int) int { return c.e.export("gc_js_arg_type", c.c, i) }

func (c webCall) Undefined(i int) bool { return c.argType(i) == 0 }
func (c webCall) Nullish(i int) bool   { return c.argType(i) < 2 }
func (c webCall) Bool(i int) bool      { return c.e.export("gc_js_arg_truthy", c.c, i) != 0 }

func (c webCall) arg(i, asString int) []byte {
	p := c.e.export("gc_js_arg", c.c, i, asString)
	if p == 0 {
		panic(rethrow{})
	}
	return c.e.take(p)
}

func (c webCall) Str(i int) string {
	var s string
	_ = json.Unmarshal(c.arg(i, 1), &s)
	return s
}

func (c webCall) JSON(i int) (json.RawMessage, error) { return c.arg(i, 0), nil }

// coreThemeFilter asks the core to check a stylesheet (core/src/theme.rs). It runs in the core's own
// instance: a stylesheet is read, never run.
func coreThemeFilter(request []byte) string {
	var m webcore.Memory
	defer m.Free()
	return webcore.Take(webcore.Call("gc_theme_filter", m.Bytes(request), len(request)))
}

// corePluginCheck asks the core to check what a plugin declares or asks to show (core/src/manifest.rs).
func corePluginCheck(request []byte) string {
	var m webcore.Memory
	defer m.Free()
	return webcore.Take(webcore.Call("gc_plugin_check", m.Bytes(request), len(request)))
}

// corePluginUnzip asks the core to unpack a plugin's zip (core/src/unzip.rs).
func corePluginUnzip(zip []byte) []byte {
	var m webcore.Memory
	defer m.Free()
	size := m.Alloc(4)
	p := webcore.Call("gc_plugin_unzip", m.Bytes(zip), len(zip), size)
	if p == 0 {
		return nil
	}
	n := webcore.Pointer(size)
	defer webcore.Call("gc_sealed_free", p, n)
	return webcore.Read(p, n)
}
