/* The plugin engine in the Rust library in core/ (core/src/js_ffi.rs). */
#ifndef GLOSSAJS_H
#define GLOSSAJS_H

#include <stddef.h>
#include <stdint.h>

typedef struct gc_js gc_js;
typedef struct gc_js_call gc_js_call;
typedef void (*gc_js_host)(uintptr_t data, int function, gc_js_call *call);

void gc_free(char *reply);
gc_js *gc_js_new(gc_js_host host, uintptr_t data, const char *spec, size_t len);
void gc_js_free(gc_js *js);
void gc_js_interrupt(const gc_js *js, int on);
char *gc_js_load(const gc_js *js, const char *name, size_t name_len, const char *code, size_t code_len);
char *gc_js_invoke(const gc_js *js, const char *name, size_t name_len, const char *args, size_t args_len, uint32_t number);
char *gc_js_settle(const gc_js *js, uint32_t promise, int ok, const char *payload, size_t len);
char *gc_js_global(const gc_js *js, const char *name, size_t len, int function);

char *gc_theme_filter(const char *request, size_t len);
char *gc_plugin_check(const char *request, size_t len);
uint8_t *gc_plugin_unzip(const uint8_t *zip, size_t len, size_t *n);
void gc_sealed_free(uint8_t *p, size_t n);

size_t gc_js_argc(const gc_js_call *call);
int gc_js_arg_type(const gc_js_call *call, size_t i);
int gc_js_arg_truthy(const gc_js_call *call, size_t i);
char *gc_js_arg(gc_js_call *call, size_t i, int as_string);
void gc_js_result(gc_js_call *call, int kind, uint32_t promise, const char *payload, size_t len);

#endif
