package biblecore

import "github.com/Perlsowisdom/glossa/internal/webcore"

func call(request string, data []byte) string {
	var m webcore.Memory
	defer m.Free()
	return webcore.Take(webcore.Call("gc_bible", m.String(request), m.Bytes(data), len(data)))
}
