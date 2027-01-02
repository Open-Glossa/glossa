// The Rust core's tasks (core/src/task/ffi.rs).
#include <stddef.h>
#include <stdint.h>

typedef struct gc_task gc_task;
gc_task *gc_task_new(const uint8_t *spec, size_t spec_len, const uint8_t *key, const uint8_t *data, size_t data_len);
uint8_t *gc_task_step(gc_task *task, uint8_t status, const uint8_t *body, size_t body_len, size_t *out_len);
void gc_task_free(gc_task *task);

typedef struct gc_cancel gc_cancel;
const gc_cancel *gc_task_canceller(gc_task *task);
void gc_task_cancel(const gc_cancel *c);
void gc_task_canceller_free(const gc_cancel *c);

void gc_sealed_free(uint8_t *p, size_t n);
