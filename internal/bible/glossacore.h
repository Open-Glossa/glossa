// The Bible part of the Rust library's C interface (core/src/bible/ffi.rs).
#ifndef GLOSSACORE_BIBLE_H
#define GLOSSACORE_BIBLE_H

void gc_free(char *reply);
char *gc_bible_import(const char *request);

#endif
