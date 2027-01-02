//go:build js

package coretask

import "github.com/Perlsowisdom/glossa/internal/webcore"

type task struct{ t int }

func newTask(spec, key, data []byte) (task, bool) {
	var m webcore.Memory
	defer m.Free()
	t := webcore.Call("gc_task_new", m.Bytes(spec), len(spec), m.Bytes(key), m.Bytes(data), len(data))
	return task{t}, t != 0
}

// step gives the task the answer to its last request and returns what it wants next.
func (k task) step(status byte, body []byte) []byte {
	var m webcore.Memory
	defer m.Free()
	n := m.Alloc(4)
	p := webcore.Call("gc_task_step", k.t, int(status), m.Bytes(body), len(body), n)
	size := webcore.Pointer(n)
	out := webcore.Read(p, size)
	webcore.Call("gc_sealed_free", p, size)
	return out
}

func (k task) free() { webcore.Call("gc_task_free", k.t) }

// canceller has nothing to do on the web: the core makes no requests there, so it is never busy when asked to stop.
func (k task) canceller() (cancel, release func()) { return func() {}, func() {} }
