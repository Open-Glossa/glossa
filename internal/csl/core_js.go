//go:build js

package csl

import "github.com/Perlsowisdom/glossa/internal/webcore"

// coreCSL sends a request to the Rust formatter and returns its reply.
func coreCSL(request string) string {
	var m webcore.Memory
	defer m.Free()
	return webcore.Take(webcore.Call("gc_csl", m.String(request)))
}
