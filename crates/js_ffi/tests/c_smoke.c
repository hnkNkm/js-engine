/*
 * C header smoke test for include/js_engine.h.
 *
 * This file is compiled with -fsyntax-only in CI; it is not built by Cargo.
 * It references every exported function and public type so signature and
 * header errors are caught at compile time.
 */
#include "js_engine.h"

#include <stddef.h>
#include <stdint.h>

int main(void) {
    js_runtime_t *rt = js_runtime_new();
    JsRuntimeHandle *alias = rt;
    if (rt == NULL || alias == NULL) {
        return 1;
    }
    if (js_engine_abi_version() != JS_ENGINE_ABI_VERSION) {
        return 2;
    }

    const uint8_t src[] = "40 + 2;";
    const size_t src_len = sizeof(src) - 1u;
    int32_t int_out = 0;
    uint8_t buf[64];
    size_t out_len = 0;

    (void)js_runtime_eval_int32(rt, src, src_len, &int_out);
    (void)js_runtime_eval_to_utf8(rt, src, src_len, buf, sizeof(buf), &out_len);
    (void)js_runtime_eval_module_utf8(rt, "", "inline.mjs", src, src_len, buf,
                                      sizeof(buf), &out_len);
    (void)js_runtime_drain_microtasks(rt);
    (void)js_runtime_has_pending_microtasks(rt);
    (void)js_runtime_gc_step(rt, 16u);

    js_runtime_set_max_heap_objects(rt, 100000u);
    js_runtime_set_max_heap_bytes(rt, 0u);
    js_runtime_set_max_call_stack_depth(rt, 1024u);
    js_runtime_set_max_fuel(rt, 1000000u);
    js_runtime_interrupt(rt);
    js_runtime_clear_interrupt(rt);

    const char *err = js_runtime_last_error(rt);
    if (err == NULL) {
        return 3;
    }
    js_runtime_clear_error(rt);

    if (JS_OK != 0 || JS_ERR_INVALID_ARG != -1 || JS_ERR_JS_ERROR != -2 ||
        JS_ERR_NOT_NUMERIC != -3 || JS_ERR_BUFFER_TOO_SMALL != -4 ||
        JS_ERR_PANIC != -5) {
        return 4;
    }

    js_runtime_free(rt);
    js_runtime_free(NULL);
    return 0;
}
