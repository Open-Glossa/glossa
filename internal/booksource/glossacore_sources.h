// The Rust core's book sources (core/src/sources/ffi.rs).
#include <stdint.h>

typedef struct Source gc_source;

gc_source *gc_source_new(const char *name, const char *dir);
void gc_source_free(gc_source *source);
char *gc_source_call(const gc_source *source, const char *request, const int32_t *cancel);
void gc_free(char *s);
