//go:build !js

package sqldriver

/*
#include "glossadb.h"

char *gc_command(gc_db *db, const uint8_t *request, size_t len);
*/
import "C"

func coreCommand(db dbHandle, request []byte) string {
	reply := C.gc_command(db, pointer(request), C.size_t(len(request)))
	defer C.gc_free(reply)
	return C.GoString(reply)
}
