package biblecore

import "github.com/Perlsowisdom/glossa/internal/webcore"

func call(request string, data []byte) []byte {
	var m webcore.Memory
	defer m.Free()
	return []byte(webcore.Take(webcore.Call("gc_bible", m.String(request), m.Bytes(data), len(data))))
}
