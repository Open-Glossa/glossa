package biblecore

import "github.com/Perlsowisdom/glossa/internal/webcore"

func call(request string) string {
	var m webcore.Memory
	defer m.Free()
	return webcore.Take(webcore.Call("gc_bible", m.String(request)))
}
