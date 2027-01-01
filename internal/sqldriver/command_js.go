package sqldriver

import "github.com/Perlsowisdom/glossa/internal/webcore"

func coreCommand(db dbHandle, request []byte) string {
	var m webcore.Memory
	defer m.Free()
	return webcore.Take(webcore.Call("gc_command", db, m.Bytes(request), len(request)))
}
