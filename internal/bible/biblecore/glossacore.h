// The Bible part of the Rust library's C interface (core/src/bible/ffi.rs).
#ifndef GLOSSACORE_BIBLE_H
#define GLOSSACORE_BIBLE_H

#include <stddef.h>
#include <stdint.h>

void gc_free(char *reply);
char *gc_bible(const char *request, const uint8_t *data, size_t len);

#endif
