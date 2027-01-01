//go:build js

package leafengine

import (
	"context"
	"errors"
	"fmt"
	"syscall/js"
)

// Engine is a running copy of the engine, run by the browser beside the program that is OpenGlossa.
type Engine struct{ exports js.Value }

// recovered turns a JavaScript exception, which syscall/js raises as a panic, into an error.
func recovered(err *error) {
	if r := recover(); r != nil {
		*err = fmt.Errorf("leaf engine: %v", r)
	}
}

// Open starts the engine. It runs in a web worker, where compiling a program without waiting is allowed.
func Open(context.Context) (e *Engine, err error) {
	wasm, err := program()
	if err != nil {
		return nil, err
	}
	defer recovered(&err)
	buf := js.Global().Get("Uint8Array").New(len(wasm))
	js.CopyBytesToJS(buf, wasm)
	w := js.Global().Get("WebAssembly")
	instance := w.Get("Instance").New(w.Get("Module").New(buf))
	return &Engine{exports: instance.Get("exports")}, nil
}

// Close lets the browser free the engine and its memory.
func (e *Engine) Close() { e.exports = js.Undefined() }

// view is n bytes of the engine's memory at ptr. It is made afresh each time, because a call can move the memory.
func (e *Engine) view(ptr uint32, n int) js.Value {
	return js.Global().Get("Uint8Array").New(e.exports.Get("memory").Get("buffer"), float64(ptr), n)
}

// call passes in to one of the engine's functions and returns a copy of what it answers.
func (e *Engine) call(name string, in []byte) (res []byte, err error) {
	defer recovered(&err)
	// A pointer past 2 GiB would arrive as a negative number.
	num := func(v js.Value) uint32 { return uint32(int64(v.Float())) }
	var ptr uint32
	if len(in) > 0 {
		ptr = num(e.exports.Call("alloc", len(in)))
		js.CopyBytesToJS(e.view(ptr, len(in)), in)
	}
	out := num(e.exports.Call(name, float64(ptr), len(in)))
	if len(in) > 0 {
		e.exports.Call("dealloc", float64(ptr), len(in))
	}
	n := int(num(e.exports.Call("last_result_len")))
	if out == 0 || n == 0 {
		return nil, errors.New("the engine gave no answer")
	}
	res = make([]byte, n)
	js.CopyBytesToGo(res, e.view(out, n))
	e.exports.Call("dealloc", float64(out), n)
	return res, nil
}
