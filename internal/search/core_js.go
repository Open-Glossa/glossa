package search

import (
	"errors"

	"github.com/Perlsowisdom/glossa/internal/webcore"
)

type (
	indexHandle = int
	bookHandle  = int
)

const noBook bookHandle = 0

func coreOpenIndex(path, folderID string) (indexHandle, error) {
	var m webcore.Memory
	defer m.Free()
	failed := m.Alloc(4)
	p := webcore.Call("gc_open", m.String(path), m.String(folderID), failed)
	if p == 0 {
		if err := decode(webcore.Take(webcore.Pointer(failed)), nil); err != nil {
			return 0, err
		}
		return 0, errors.New("cannot open")
	}
	return p, nil
}

func coreCloseIndex(p indexHandle) { webcore.Call("gc_close", p) }
func coreFreeBook(b bookHandle)    { webcore.Call("gc_free_book", b) }

func coreReadBook(path, format string) (string, bookHandle) {
	var m webcore.Memory
	defer m.Free()
	out := m.Alloc(4)
	reply := webcore.Take(webcore.Call("gc_read_book", m.String(path), m.String(format), out))
	return reply, webcore.Pointer(out)
}

func coreBook(sections string) (string, bookHandle) {
	var m webcore.Memory
	defer m.Free()
	out := m.Alloc(4)
	reply := webcore.Take(webcore.Call("gc_book", m.String(sections), out))
	return reply, webcore.Pointer(out)
}

func coreSections(path, format string) string {
	var m webcore.Memory
	defer m.Free()
	return webcore.Take(webcore.Call("gc_sections", m.String(path), m.String(format)))
}

func coreCall(p indexHandle, request string, b bookHandle) string {
	var m webcore.Memory
	defer m.Free()
	return webcore.Take(webcore.Call("gc_call", p, m.String(request), b))
}
