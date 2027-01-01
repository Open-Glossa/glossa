package bible

import "github.com/Perlsowisdom/glossa/internal/webcore"

func coreImport(request string) string {
	var m webcore.Memory
	defer m.Free()
	return webcore.Take(webcore.Call("gc_bible_import", m.String(request)))
}
