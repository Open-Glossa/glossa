// The C interface to the Rust citation formatter (core/src/csl/ffi.rs).
char *gc_csl(const char *request);
void gc_free(char *s);
