// The part of the Rust core that seals and opens sync files (core/src/sealed.rs).
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

uint8_t *gc_seal(const uint8_t *key, const uint8_t *nonce, uint8_t kind, const uint8_t *device, size_t device_len,
	uint64_t seq, const uint8_t *plain, size_t plain_len, size_t *out_len);
uint8_t *gc_unseal(const uint8_t *key, const uint8_t *data, size_t data_len, uint8_t kind, const uint8_t *device,
	size_t device_len, uint64_t seq, size_t *out_len, uint32_t *refused);
bool gc_derive_key(const uint8_t *password, size_t password_len, const uint8_t *salt, size_t salt_len,
	uint32_t time, uint32_t memory_kib, uint32_t threads, uint8_t *out);
void gc_sealed_free(uint8_t *p, size_t n);

// Sync's tasks (core/src/sync/ffi.rs).
typedef struct gc_task gc_task;
gc_task *gc_task_new(const uint8_t *spec, size_t spec_len, const uint8_t *key, const uint8_t *data, size_t data_len);
uint8_t *gc_task_step(gc_task *task, uint8_t status, const uint8_t *body, size_t body_len, size_t *out_len);
void gc_task_free(gc_task *task);
