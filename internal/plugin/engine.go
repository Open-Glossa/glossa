package plugin

import (
	"encoding/json"
	"fmt"
)

// A jsEngine is one plugin's JavaScript runtime: QuickJS, run by the Rust library in core/ (core/src/js.rs).
// Desktop and phone builds link the library (engine_rust.go); the web build calls it as a second
// WebAssembly module (engine_web.go).
//
// An engine is used from the plugin's goroutine only, except for interrupt.
type jsEngine interface {
	// load runs the plugin's code.
	load(filename, code string) jsRan
	// call runs a handler with args (a JSON array). Its end reaches the host as fnDone with the number.
	call(name string, args []byte, number int) jsRan
	// settle settles a promise a host function returned: payload is the value's JSON, or a jsFault's.
	settle(promise int, ok bool, payload []byte) jsRan
	// global adds a global function answered by the host function of that number (tests).
	global(name string, function int) jsRan
	// interrupt stops, or lets go on, what is running. Safe from any goroutine.
	interrupt(on bool)
	close()
}

// jsSpec is the glossa object an engine builds: plain values, and functions named "name", "part.name"
// (both on glossa) or "console.name". A function is called back by its place in the list.
type jsSpec struct {
	Consts map[string]any `json:"consts"`
	Funcs  []string       `json:"funcs"`
	// StepMS is the time one run may take, when the engine has to keep it itself.
	StepMS int64 `json:"step_ms,omitempty"`
}

// The host function numbers an engine uses for its own calls.
const (
	fnRegister = -1 // glossa.register was called: the argument lists the handlers' names
	fnDone     = -2 // a handler call ended: its number, whether it succeeded, and the outcome as JSON text
)

// jsHost is the Go side of an engine: every glossa function comes through it.
type jsHost func(function int, c jsCall) jsValue

// A jsCall is the arguments of one call of a host function. Reading one converts it as JavaScript does.
type jsCall interface {
	Len() int
	Undefined(i int) bool
	// Nullish is true for undefined and null.
	Nullish(i int) bool
	// Str is String(argument).
	Str(i int) string
	Bool(i int) bool
	// JSON is JSON.stringify(argument), "null" when there is no JSON for it.
	JSON(i int) (json.RawMessage, error)
}

// A jsValue is what a host function returns: nil (undefined), a jsPromise, a jsRejected, or any Go value,
// which reaches the plugin through JSON.
type jsValue any

// jsPromise is a promise that settle settles.
type jsPromise int

// jsRejected is a promise that has already failed.
type jsRejected jsFault

// jsFault is a JavaScript error as it crosses between the two languages.
type jsFault struct {
	Message string `json:"msg"`
	Stack   string `json:"stack,omitempty"`
	Plain   bool   `json:"plain,omitempty"`
	Code    string `json:"code,omitempty"`
}

// jsThrow is what a host function panics with to throw in the plugin.
type jsThrow struct {
	jsFault
	typeError bool
}

// What a host function's answer is, as gc_js_result takes it.
const (
	resultValue     = 1
	resultPromise   = 2
	resultRejected  = 3
	resultThrow     = 4
	resultTypeError = 5
	resultRethrow   = 6
)

// rethrow is the panic for an argument whose conversion threw in the plugin.
type rethrow struct{}

// readRan reads an engine's answer to running something.
func readRan(s string) jsRan {
	var out jsRan
	if err := json.Unmarshal([]byte(s), &out); err != nil {
		out.Fault = &jsFault{Message: "the plugin engine gave no answer"}
	}
	return out
}

// jsRan is how running something ended.
type jsRan struct {
	Interrupted bool     `json:"interrupted"`
	NoHandler   bool     `json:"noHandler"`
	Fault       *jsFault `json:"fault"`
	// Lost says the engine itself failed and cannot be used again (the web version).
	Lost bool `json:"-"`
}

// hostArg reads a JavaScript value out of JSON a host function got.
func hostArg[T any](c jsCall, i int) (T, error) {
	var v T
	raw, err := c.JSON(i)
	if err == nil {
		err = json.Unmarshal(raw, &v)
	}
	if err != nil {
		return v, fmt.Errorf("argument %d: %w", i, err)
	}
	return v, nil
}
