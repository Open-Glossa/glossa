/* The C interface of core/src/integrations/ffi.rs. */
#include <stdint.h>
#include <stdlib.h>

typedef struct gc_connections gc_connections;

gc_connections *gc_connections_new(void);
void gc_connections_free(gc_connections *);
char *gc_connections_call(const gc_connections *, const char *request, const int32_t *cancel);
void gc_free(char *);
