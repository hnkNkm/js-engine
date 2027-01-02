/*
 * js_engine.h - C ABI for the scratch Rust JavaScript engine (js_ffi).
 *
 * Threading: a js_runtime_t is single-threaded and not thread-safe. Do not call
 * runtime functions from multiple threads concurrently. The only exception is
 * that js_runtime_interrupt() / js_runtime_clear_interrupt() may be called from
 * another thread while the runtime thread is executing JavaScript, as long as
 * the handle is not freed concurrently. js_runtime_free() must be called only
 * after all other calls have returned.
 *
 * Ownership: js_runtime_new() transfers ownership of the returned handle to the
 * caller, who must release it with js_runtime_free(). Strings returned by
 * js_runtime_last_error() are borrowed from the runtime and must never be freed.
 *
 * Error model: functions returning int32_t return JS_OK (0) on success or a
 * negative JS_ERR_* status. After a failure (except when the handle/result is
 * null), js_runtime_last_error() returns a NUL-terminated UTF-8 description of
 * the last error. Pointers returned by js_runtime_last_error() remain valid
 * until the next call that records or clears an error on the same runtime or
 * until js_runtime_free().
 */
#ifndef JS_ENGINE_H
#define JS_ENGINE_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* Library version. Keep in sync with workspace Cargo.toml version. */
#define JS_ENGINE_VERSION_MAJOR 0
#define JS_ENGINE_VERSION_MINOR 1
#define JS_ENGINE_VERSION_PATCH 0
#define JS_ENGINE_VERSION_STRING "0.1.0"

/* C ABI version reported by js_engine_abi_version(). */
#define JS_ENGINE_ABI_VERSION 1u

/* Status codes returned by C ABI functions. */
#define JS_OK 0
#define JS_ERR_INVALID_ARG (-1)
#define JS_ERR_JS_ERROR (-2)
#define JS_ERR_NOT_NUMERIC (-3)
#define JS_ERR_BUFFER_TOO_SMALL (-4)
#define JS_ERR_PANIC (-5)

/*
 * Opaque runtime handle. The underlying Rust type is JsRuntimeHandle; the
 * public alias js_runtime_t is the preferred spelling in C.
 */
typedef struct JsRuntimeHandle JsRuntimeHandle;
typedef JsRuntimeHandle js_runtime_t;

/* Returns the C ABI version implemented by the linked library. */
uint32_t js_engine_abi_version(void);

/*
 * Allocates a new runtime with default builtins. Returns NULL on allocation
 * failure or contained panic. Release with js_runtime_free().
 */
js_runtime_t *js_runtime_new(void);

/*
 * Frees a runtime handle. Passing NULL is a no-op. Do not use the handle (or
 * any string borrowed from it) after this call.
 */
void js_runtime_free(js_runtime_t *handle);

/*
 * Returns the last error message for `handle` (NUL-terminated UTF-8), or ""
 * when no error is recorded or `handle` is NULL. The returned pointer is owned
 * by the runtime; do not free it. See the error-model comment above for its
 * lifetime.
 */
const char *js_runtime_last_error(const js_runtime_t *handle);

/* Clears the recorded last error message. Passing NULL is a no-op. */
void js_runtime_clear_error(js_runtime_t *handle);

/*
 * Evaluates UTF-8 JS source as a script, drains queued microtasks, and writes
 * an int32 result to *out_value. Numeric results are truncated to int32;
 * non-finite or non-numeric results fail with JS_ERR_NOT_NUMERIC.
 *
 * Returns JS_OK, JS_ERR_INVALID_ARG (null pointer or invalid UTF-8),
 * JS_ERR_JS_ERROR (compile/runtime/microtask error), JS_ERR_NOT_NUMERIC, or
 * JS_ERR_PANIC.
 */
int32_t js_runtime_eval_int32(js_runtime_t *handle,
                              const uint8_t *src_ptr,
                              size_t src_len,
                              int32_t *out_value);

/*
 * Evaluates UTF-8 JS source as a script, drains queued microtasks, and writes
 * the formatted UTF-8 result to out_buf. On success or JS_ERR_BUFFER_TOO_SMALL,
 * *out_len receives the full required byte length; no NUL terminator is
 * written. If out_cap is 0, out_buf may be NULL to query the required length.
 *
 * Returns JS_OK, JS_ERR_INVALID_ARG (null pointer or invalid UTF-8),
 * JS_ERR_JS_ERROR, JS_ERR_BUFFER_TOO_SMALL (out_cap too small), or
 * JS_ERR_PANIC.
 */
int32_t js_runtime_eval_to_utf8(js_runtime_t *handle,
                                const uint8_t *src_ptr,
                                size_t src_len,
                                uint8_t *out_buf,
                                size_t out_cap,
                                size_t *out_len);

/*
 * Evaluates a UTF-8 ES module from an inline source override, drains queued
 * microtasks, and writes the formatted module namespace object to out_buf
 * (same output sizing rules as js_runtime_eval_to_utf8).
 *
 * referrer and specifier are NUL-terminated UTF-8 strings used for module
 * identity/resolution. The runtime uses the default stdout host hooks, which
 * have no module loader: static/dynamic imports not already in the module cache
 * fail. Inline source evaluation itself requires no loader and uses the default
 * realm.
 *
 * Returns JS_OK, JS_ERR_INVALID_ARG, JS_ERR_JS_ERROR,
 * JS_ERR_BUFFER_TOO_SMALL, or JS_ERR_PANIC.
 */
int32_t js_runtime_eval_module_utf8(js_runtime_t *handle,
                                    const char *referrer,
                                    const char *specifier,
                                    const uint8_t *src_ptr,
                                    size_t src_len,
                                    uint8_t *out_buf,
                                    size_t out_cap,
                                    size_t *out_len);

/*
 * Drains queued microtasks (Promises / async-await) on the default realm.
 * Returns the number of executed microtasks (>= 0), JS_ERR_INVALID_ARG if
 * handle is NULL, JS_ERR_JS_ERROR if execution raised an uncaught error, or
 * JS_ERR_PANIC.
 */
int32_t js_runtime_drain_microtasks(js_runtime_t *handle);

/*
 * Returns 1 if microtasks are pending on the default realm, 0 if none are
 * pending, or JS_ERR_INVALID_ARG if handle is NULL.
 */
int32_t js_runtime_has_pending_microtasks(const js_runtime_t *handle);

/*
 * Advances incremental Tri-Color Mark & Sweep GC by work_budget nodes.
 * Returns 1 when a full GC cycle finished, 0 when more work remains, -1
 * (JS_ERR_INVALID_ARG) if handle is NULL, or JS_ERR_PANIC.
 */
int32_t js_runtime_gc_step(js_runtime_t *handle, size_t work_budget);

/* Sets the maximum live heap allocations; 0 disables the limit. */
void js_runtime_set_max_heap_objects(js_runtime_t *handle, size_t limit);

/* Sets the maximum estimated heap size in bytes; 0 disables the limit. */
void js_runtime_set_max_heap_bytes(js_runtime_t *handle, size_t bytes);

/* Sets the maximum JS call stack depth; 0 disables the limit. */
void js_runtime_set_max_call_stack_depth(js_runtime_t *handle, size_t depth);

/*
 * Sets the maximum instruction fuel for top-level execution; 0 disables the
 * limit. Exceeding fuel fails evaluation with JS_ERR_JS_ERROR and an
 * "execution interrupted" error message.
 */
void js_runtime_set_max_fuel(js_runtime_t *handle, uint64_t fuel);

/*
 * Requests interruption of the currently executing script. Thread-safe while
 * the runtime is alive and executing on another thread (do not free the handle
 * concurrently). The flag is cleared at the start of the next top-level
 * evaluation; use js_runtime_clear_interrupt() to cancel a pending request.
 */
void js_runtime_interrupt(js_runtime_t *handle);
void js_runtime_clear_interrupt(js_runtime_t *handle);

#ifdef __cplusplus
}
#endif

#endif /* JS_ENGINE_H */
