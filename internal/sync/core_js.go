//go:build js

package sync

import (
	"errors"
	"strconv"
	"syscall/js"

	"github.com/Perlsowisdom/glossa/internal/webcore"
)

// take copies a buffer the core made and frees it.
func take(p, n int) []byte {
	b := webcore.Read(p, n)
	webcore.Call("gc_sealed_free", p, n)
	return b
}

// u64 is a number passed to the core where it takes 64 bits.
func u64(v uint64) js.Value { return js.Global().Call("BigInt", strconv.FormatUint(v, 10)) }

func coreSeal(key, nonce []byte, kind byte, device string, seq uint64, plain []byte) ([]byte, error) {
	var m webcore.Memory
	defer m.Free()
	n := m.Alloc(4)
	p := webcore.Call("gc_seal", m.Bytes(key), m.Bytes(nonce), int(kind), m.Bytes([]byte(device)), len(device), u64(seq),
		m.Bytes(plain), len(plain), n)
	if p == 0 {
		return nil, errors.New("sync: could not seal a file")
	}
	return take(p, webcore.Pointer(n)), nil
}

// coreOpen returns why the file was refused, or 0 and its text.
func coreOpen(key, data []byte, kind byte, device string, seq uint64) ([]byte, uint32) {
	var m webcore.Memory
	defer m.Free()
	n, refused := m.Alloc(4), m.Alloc(4)
	p := webcore.Call("gc_unseal", m.Bytes(key), m.Bytes(data), len(data), int(kind), m.Bytes([]byte(device)), len(device),
		u64(seq), n, refused)
	if p == 0 {
		return nil, uint32(webcore.Pointer(refused))
	}
	return take(p, webcore.Pointer(n)), 0
}

func coreDeriveKey(password, salt []byte, time, memoryKiB, threads uint32) ([]byte, bool) {
	var m webcore.Memory
	defer m.Free()
	out := m.Alloc(32)
	ok := webcore.Call("gc_derive_key", m.Bytes(password), len(password), m.Bytes(salt), len(salt), int(time),
		int(memoryKiB), int(threads), out)
	// A boolean comes back as a number.
	if ok == 0 {
		return nil, false
	}
	return webcore.Read(out, 32), true
}

type coreTask struct{ t int }

func newCoreTask(spec, key, data []byte) (coreTask, bool) {
	var m webcore.Memory
	defer m.Free()
	t := webcore.Call("gc_task_new", m.Bytes(spec), len(spec), m.Bytes(key), m.Bytes(data), len(data))
	return coreTask{t}, t != 0
}

// step gives the task the answer to its last request and returns what it wants next.
func (c coreTask) step(status byte, body []byte) []byte {
	var m webcore.Memory
	defer m.Free()
	n := m.Alloc(4)
	p := webcore.Call("gc_task_step", c.t, int(status), m.Bytes(body), len(body), n)
	return take(p, webcore.Pointer(n))
}

func (c coreTask) free() { webcore.Call("gc_task_free", c.t) }
