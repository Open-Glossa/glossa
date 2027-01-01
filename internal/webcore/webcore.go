//go:build js

// Package webcore calls the Rust core in the web build, where it is a second WebAssembly module with
// its own memory. The page's worker puts it at globalThis.glossaCore (frontend/src/web/core.ts).
// Pointers here are addresses in the core's memory.
package webcore

import (
	"encoding/binary"
	"errors"
	"syscall/js"
)

func core() js.Value { return js.Global().Get("glossaCore") }

// Call calls one of the core's functions. A function that returns nothing gives 0.
func Call(name string, args ...any) int {
	v := core().Get("exports").Call(name, args...)
	if v.Type() != js.TypeNumber {
		return 0
	}
	return v.Int()
}

// view is n bytes of the core's memory. It is good only until the next call, which may grow it.
func view(p, n int) js.Value { return core().Call("bytes", p, n) }

// Read copies n bytes out of the core's memory.
func Read(p, n int) []byte {
	b := make([]byte, n)
	js.CopyBytesToGo(b, view(p, n))
	return b
}

// Pointer reads a pointer or size from the core's memory.
func Pointer(p int) int { return int(binary.LittleEndian.Uint32(Read(p, 4))) }

// Error takes the core's error message and frees it.
func Error(p int) error { return errors.New(Take(p)) }

// Take reads a string the core made and frees it.
func Take(p int) string {
	s := core().Call("string", p).String()
	Call("gc_free", p)
	return s
}

// Memory is memory in the core for one call's arguments.
type Memory struct{ held [][2]int }

// Alloc returns n zeroed bytes.
func (m *Memory) Alloc(n int) int {
	p := Call("gc_alloc", max(n, 1))
	m.held = append(m.held, [2]int{p, max(n, 1)})
	return p
}

// Bytes copies b into the core's memory.
func (m *Memory) Bytes(b []byte) int {
	p := m.Alloc(len(b))
	js.CopyBytesToJS(view(p, len(b)), b)
	return p
}

// String copies s into the core's memory as a C string.
func (m *Memory) String(s string) int { return m.Bytes(append([]byte(s), 0)) }

func (m *Memory) Free() {
	for _, a := range m.held {
		Call("gc_dealloc", a[0], a[1])
	}
	m.held = nil
}
