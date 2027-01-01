// The C interface of the Rust library in core/ (core/src/ffi.rs).
#ifndef GLOSSACORE_H
#define GLOSSACORE_H

typedef struct gc_index gc_index;
typedef struct gc_book_t gc_book_t;

void gc_free(char *reply);
gc_index *gc_open(const char *path, const char *folder, char **err);
void gc_close(gc_index *ix);
char *gc_read_book(const char *path, const char *format, gc_book_t **book);
char *gc_book(const char *sections, gc_book_t **book);
char *gc_sections(const char *path, const char *format);
void gc_free_book(gc_book_t *book);
char *gc_call(const gc_index *ix, const char *request, const gc_book_t *book);

#endif
