use std::ffi::{CStr, CString};
use std::os::raw::c_char;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::ptr;
use std::slice;
use std::str;

use js_vm::{InterruptHandle, JsValue, Runtime, StdoutHostHooks};

/// ABI version reported by `js_engine_abi_version`.
pub const JS_ENGINE_ABI_VERSION: u32 = 1;

const JS_ERR_INVALID_ARG: i32 = -1;
const JS_ERR_JS_ERROR: i32 = -2;
const JS_ERR_NOT_NUMERIC: i32 = -3;
const JS_ERR_BUFFER_TOO_SMALL: i32 = -4;
const JS_ERR_PANIC: i32 = -5;

static EMPTY_CSTR: &[u8] = b"\0";

/// Opaque C handle to a JS engine runtime instance.
///
/// The runtime itself is single-threaded; `interrupt` is a shared atomic handle
/// that may be signalled from another thread while the runtime is executing.
pub struct JsRuntimeHandle {
    runtime: Runtime,
    interrupt: InterruptHandle,
    last_error: CString,
}

fn set_error(handle: &mut JsRuntimeHandle, message: &str) {
    let cleaned = message.replace('\0', " ");
    handle.last_error = CString::new(cleaned).unwrap_or_default();
}

fn clear_error(handle: &mut JsRuntimeHandle) {
    handle.last_error = CString::default();
}

/// Writes formatted UTF-8 output and validates the caller-provided buffer.
unsafe fn write_utf8_output(
    handle: &mut JsRuntimeHandle,
    text: &str,
    out_buf: *mut u8,
    out_cap: usize,
    out_len: *mut usize,
) -> i32 {
    let bytes = text.as_bytes();
    unsafe { *out_len = bytes.len() };
    if bytes.len() > out_cap {
        set_error(
            handle,
            &format!(
                "output buffer too small: need {} bytes, have {}",
                bytes.len(),
                out_cap
            ),
        );
        return JS_ERR_BUFFER_TOO_SMALL;
    }
    if !bytes.is_empty() {
        let dst = unsafe { slice::from_raw_parts_mut(out_buf, bytes.len()) };
        dst.copy_from_slice(bytes);
    }
    0
}

/// Returns the C ABI version implemented by this library.
#[no_mangle]
pub extern "C" fn js_engine_abi_version() -> u32 {
    catch_unwind(AssertUnwindSafe(|| JS_ENGINE_ABI_VERSION)).unwrap_or(0)
}

/// Allocates a new JS runtime with default builtins.
///
/// Returns null if allocation or initialization panics. The returned handle is
/// owned by the caller and must be released with `js_runtime_free`.
#[no_mangle]
pub extern "C" fn js_runtime_new() -> *mut JsRuntimeHandle {
    catch_unwind(AssertUnwindSafe(|| {
        let runtime = Runtime::new(Box::new(StdoutHostHooks));
        let interrupt = runtime.interrupt.clone();
        Box::into_raw(Box::new(JsRuntimeHandle {
            runtime,
            interrupt,
            last_error: CString::default(),
        }))
    }))
    .unwrap_or(ptr::null_mut())
}

/// Frees a JS runtime handle allocated by `js_runtime_new`.
///
/// Passing null is a no-op. The handle must not be used after this call, and
/// no other thread may be inside a runtime call or holding `last_error`.
///
/// # Safety
/// `handle` must either be null or a valid pointer returned by `js_runtime_new`
/// that has not already been freed.
#[no_mangle]
pub unsafe extern "C" fn js_runtime_free(handle: *mut JsRuntimeHandle) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        if !handle.is_null() {
            drop(unsafe { Box::from_raw(handle) });
        }
    }));
}

/// Returns the last error message for `handle` as a NUL-terminated UTF-8 string.
///
/// Returns `""` if no error is recorded or `handle` is null. The returned
/// pointer is owned by the runtime and remains valid until the next call that
/// records/clears an error on the same runtime (eval, module eval, microtask
/// drain, `js_runtime_clear_error`) or `js_runtime_free`. Never free it.
///
/// # Safety
/// `handle` must be null or a valid pointer from `js_runtime_new` that has not
/// been freed.
#[no_mangle]
pub unsafe extern "C" fn js_runtime_last_error(handle: *const JsRuntimeHandle) -> *const c_char {
    if handle.is_null() {
        return EMPTY_CSTR.as_ptr().cast();
    }
    catch_unwind(AssertUnwindSafe(|| {
        let h = unsafe { &*handle };
        h.last_error.as_ptr()
    }))
    .unwrap_or(EMPTY_CSTR.as_ptr().cast())
}

/// Clears the recorded last error message on `handle`.
///
/// Passing null is a no-op.
///
/// # Safety
/// `handle` must be null or a valid pointer from `js_runtime_new` that has not
/// been freed.
#[no_mangle]
pub unsafe extern "C" fn js_runtime_clear_error(handle: *mut JsRuntimeHandle) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        if !handle.is_null() {
            let h = unsafe { &mut *handle };
            clear_error(h);
        }
    }));
}

/// Evaluates UTF-8 JS source, drains pending microtasks, and writes an `i32`
/// result to `out_value`.
///
/// Returns `0` on success, `-1` on null/invalid input (including invalid UTF-8),
/// `-2` on a JS/compile/microtask error, `-3` if the script result is not an
/// integer or finite numeric value, or `-5` if an internal panic was contained.
/// On any negative status (except when `handle` is null), `js_runtime_last_error`
/// holds a human-readable description.
///
/// # Safety
/// - `handle` must be a valid pointer from `js_runtime_new`.
/// - `src_ptr` must be valid for reads of `src_len` bytes.
/// - `out_value` must be a valid writable pointer to `i32`.
#[no_mangle]
pub unsafe extern "C" fn js_runtime_eval_int32(
    handle: *mut JsRuntimeHandle,
    src_ptr: *const u8,
    src_len: usize,
    out_value: *mut i32,
) -> i32 {
    catch_unwind(AssertUnwindSafe(|| {
        if handle.is_null() {
            return JS_ERR_INVALID_ARG;
        }
        let h = unsafe { &mut *handle };
        clear_error(h);
        if src_ptr.is_null() || out_value.is_null() {
            set_error(h, "null pointer argument");
            return JS_ERR_INVALID_ARG;
        }
        let bytes = unsafe { slice::from_raw_parts(src_ptr, src_len) };
        let Ok(src) = str::from_utf8(bytes) else {
            set_error(h, "source is not valid UTF-8");
            return JS_ERR_INVALID_ARG;
        };
        let realm = h.runtime.default_realm();
        let val = match h.runtime.eval_script(realm, src, false) {
            Ok(v) => v,
            Err(e) => {
                let msg = h.runtime.format_error(&e);
                set_error(h, &msg);
                return JS_ERR_JS_ERROR;
            }
        };
        if let Err(e) = h.runtime.drain_microtasks(realm) {
            let msg = h.runtime.format_error(&e);
            set_error(h, &msg);
            return JS_ERR_JS_ERROR;
        }
        if let Some(i) = val.as_int32() {
            unsafe { *out_value = i };
            0
        } else if let Some(n) = val.as_f64() {
            if n.is_finite() {
                unsafe { *out_value = n as i32 };
                0
            } else {
                set_error(h, "result is not a finite number");
                JS_ERR_NOT_NUMERIC
            }
        } else {
            set_error(h, "result is not an integer or numeric value");
            JS_ERR_NOT_NUMERIC
        }
    }))
    .unwrap_or(JS_ERR_PANIC)
}

/// Evaluates UTF-8 JS source, drains pending microtasks, and writes the formatted
/// UTF-8 result into `out_buf` (up to `out_cap` bytes). Always writes the full
/// required byte length to `out_len` on success or buffer-too-small.
///
/// Returns `0` on success, `-1` on null/invalid input (including invalid UTF-8),
/// `-2` on a JS/compile/microtask error, `-4` if `out_cap` is smaller than the
/// formatted result, or `-5` if an internal panic was contained.
///
/// # Safety
/// - `handle` must be a valid pointer from `js_runtime_new`.
/// - `src_ptr` must be valid for reads of `src_len` bytes.
/// - `out_len` must be a valid writable pointer to `usize`.
/// - If `out_cap > 0`, `out_buf` must be valid for writes of `out_cap` bytes.
#[no_mangle]
pub unsafe extern "C" fn js_runtime_eval_to_utf8(
    handle: *mut JsRuntimeHandle,
    src_ptr: *const u8,
    src_len: usize,
    out_buf: *mut u8,
    out_cap: usize,
    out_len: *mut usize,
) -> i32 {
    catch_unwind(AssertUnwindSafe(|| {
        if handle.is_null() {
            return JS_ERR_INVALID_ARG;
        }
        let h = unsafe { &mut *handle };
        clear_error(h);
        if src_ptr.is_null() || out_len.is_null() || (out_cap > 0 && out_buf.is_null()) {
            set_error(h, "null pointer argument");
            return JS_ERR_INVALID_ARG;
        }
        let bytes = unsafe { slice::from_raw_parts(src_ptr, src_len) };
        let Ok(src) = str::from_utf8(bytes) else {
            set_error(h, "source is not valid UTF-8");
            return JS_ERR_INVALID_ARG;
        };
        let realm = h.runtime.default_realm();
        let val = match h.runtime.eval_script(realm, src, false) {
            Ok(v) => v,
            Err(e) => {
                let msg = h.runtime.format_error(&e);
                set_error(h, &msg);
                return JS_ERR_JS_ERROR;
            }
        };
        if let Err(e) = h.runtime.drain_microtasks(realm) {
            let msg = h.runtime.format_error(&e);
            set_error(h, &msg);
            return JS_ERR_JS_ERROR;
        }
        let formatted = h.runtime.format_value(val);
        unsafe { write_utf8_output(h, &formatted, out_buf, out_cap, out_len) }
    }))
    .unwrap_or(JS_ERR_PANIC)
}

/// Evaluates a UTF-8 ES module from an inline source override, drains pending
/// microtasks, and writes the formatted module namespace object into `out_buf`
/// (up to `out_cap` bytes). `referrer` and `specifier` are NUL-terminated UTF-8
/// strings used for module identity and relative resolution.
///
/// The default `StdoutHostHooks` has no module loader, so static/dynamic
/// imports that are not already in the module cache fail with a JS error; the
/// inline source itself is evaluated without a loader and uses the default
/// realm.
///
/// Returns `0`, `-1`, `-2`, `-4`, or `-5` with the same meanings as
/// `js_runtime_eval_to_utf8`.
///
/// # Safety
/// - `handle` must be a valid pointer from `js_runtime_new`.
/// - `referrer` and `specifier` must be valid NUL-terminated UTF-8 C strings.
/// - `src_ptr` must be valid for reads of `src_len` bytes.
/// - `out_len` must be a valid writable pointer to `usize`.
/// - If `out_cap > 0`, `out_buf` must be valid for writes of `out_cap` bytes.
#[no_mangle]
pub unsafe extern "C" fn js_runtime_eval_module_utf8(
    handle: *mut JsRuntimeHandle,
    referrer: *const c_char,
    specifier: *const c_char,
    src_ptr: *const u8,
    src_len: usize,
    out_buf: *mut u8,
    out_cap: usize,
    out_len: *mut usize,
) -> i32 {
    catch_unwind(AssertUnwindSafe(|| {
        if handle.is_null() {
            return JS_ERR_INVALID_ARG;
        }
        let h = unsafe { &mut *handle };
        clear_error(h);
        if referrer.is_null()
            || specifier.is_null()
            || src_ptr.is_null()
            || out_len.is_null()
            || (out_cap > 0 && out_buf.is_null())
        {
            set_error(h, "null pointer argument");
            return JS_ERR_INVALID_ARG;
        }
        let Ok(referrer) = unsafe { CStr::from_ptr(referrer) }.to_str() else {
            set_error(h, "referrer is not valid UTF-8");
            return JS_ERR_INVALID_ARG;
        };
        let Ok(specifier) = unsafe { CStr::from_ptr(specifier) }.to_str() else {
            set_error(h, "specifier is not valid UTF-8");
            return JS_ERR_INVALID_ARG;
        };
        let bytes = unsafe { slice::from_raw_parts(src_ptr, src_len) };
        let Ok(src) = str::from_utf8(bytes) else {
            set_error(h, "module source is not valid UTF-8");
            return JS_ERR_INVALID_ARG;
        };
        let realm = h.runtime.default_realm();
        let exports = match h
            .runtime
            .eval_module(realm, referrer, specifier, Some(src), false)
        {
            Ok(exports) => exports,
            Err(e) => {
                let msg = h.runtime.format_error(&e);
                set_error(h, &msg);
                return JS_ERR_JS_ERROR;
            }
        };
        if let Err(e) = h.runtime.drain_microtasks(realm) {
            let msg = h.runtime.format_error(&e);
            set_error(h, &msg);
            return JS_ERR_JS_ERROR;
        }
        let formatted = h.runtime.format_value(JsValue::from_object(exports));
        unsafe { write_utf8_output(h, &formatted, out_buf, out_cap, out_len) }
    }))
    .unwrap_or(JS_ERR_PANIC)
}

/// Drains queued microtasks (Promises / `async`/`await`) on the default realm.
///
/// Returns the number of executed microtasks (`>= 0`), `-1` if `handle` is null,
/// `-2` if execution raised an uncaught error, or `-5` on contained panic.
///
/// # Safety
/// `handle` must be a valid pointer from `js_runtime_new`.
#[no_mangle]
pub unsafe extern "C" fn js_runtime_drain_microtasks(handle: *mut JsRuntimeHandle) -> i32 {
    catch_unwind(AssertUnwindSafe(|| {
        if handle.is_null() {
            return JS_ERR_INVALID_ARG;
        }
        let h = unsafe { &mut *handle };
        clear_error(h);
        let realm = h.runtime.default_realm();
        match h.runtime.drain_microtasks(realm) {
            Ok(n) => i32::try_from(n).unwrap_or(i32::MAX),
            Err(e) => {
                let msg = h.runtime.format_error(&e);
                set_error(h, &msg);
                JS_ERR_JS_ERROR
            }
        }
    }))
    .unwrap_or(JS_ERR_PANIC)
}

/// Returns `1` if microtasks are pending on the default realm, `0` if none are
/// pending, or `-1` if `handle` is null.
///
/// # Safety
/// `handle` must be a valid pointer from `js_runtime_new`.
#[no_mangle]
pub unsafe extern "C" fn js_runtime_has_pending_microtasks(handle: *const JsRuntimeHandle) -> i32 {
    catch_unwind(AssertUnwindSafe(|| {
        if handle.is_null() {
            return JS_ERR_INVALID_ARG;
        }
        let h = unsafe { &*handle };
        let realm = h.runtime.default_realm();
        i32::from(h.runtime.has_pending_microtasks_for(realm))
    }))
    .unwrap_or(JS_ERR_PANIC)
}

/// Advances incremental Tri-Color Mark & Sweep GC by `work_budget` nodes.
///
/// Returns `1` when a full GC cycle finished, `0` when more steps remain,
/// `-1` if `handle` is null, or `-5` on contained panic.
///
/// # Safety
/// `handle` must be a valid pointer from `js_runtime_new`.
#[no_mangle]
pub unsafe extern "C" fn js_runtime_gc_step(
    handle: *mut JsRuntimeHandle,
    work_budget: usize,
) -> i32 {
    catch_unwind(AssertUnwindSafe(|| {
        if handle.is_null() {
            return JS_ERR_INVALID_ARG;
        }
        let h = unsafe { &mut *handle };
        i32::from(h.runtime.gc_step(work_budget))
    }))
    .unwrap_or(JS_ERR_PANIC)
}

/// Sets the maximum allowed live heap allocations (`0` disables the limit).
///
/// # Safety
/// `handle` must be a valid pointer from `js_runtime_new`.
#[no_mangle]
pub unsafe extern "C" fn js_runtime_set_max_heap_objects(
    handle: *mut JsRuntimeHandle,
    limit: usize,
) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        if handle.is_null() {
            return;
        }
        let h = unsafe { &mut *handle };
        let opt = if limit == 0 { None } else { Some(limit) };
        h.runtime.set_max_heap_objects(opt);
    }));
}

/// Sets the maximum estimated heap size in bytes (`0` disables the limit).
///
/// # Safety
/// `handle` must be a valid pointer from `js_runtime_new`.
#[no_mangle]
pub unsafe extern "C" fn js_runtime_set_max_heap_bytes(handle: *mut JsRuntimeHandle, bytes: usize) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        if handle.is_null() {
            return;
        }
        let h = unsafe { &mut *handle };
        let opt = if bytes == 0 { None } else { Some(bytes) };
        h.runtime.set_max_heap_bytes(opt);
    }));
}

/// Sets the maximum JS call stack depth. `0` disables the limit (implemented
/// as an unbounded depth).
///
/// # Safety
/// `handle` must be a valid pointer from `js_runtime_new`.
#[no_mangle]
pub unsafe extern "C" fn js_runtime_set_max_call_stack_depth(
    handle: *mut JsRuntimeHandle,
    depth: usize,
) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        if handle.is_null() {
            return;
        }
        let h = unsafe { &mut *handle };
        let effective = if depth == 0 { usize::MAX } else { depth };
        h.runtime.set_max_call_stack_depth(effective);
    }));
}

/// Sets the maximum instruction fuel per top-level evaluation.
///
/// `0` disables the fuel limit. Fuel is reset for each top-level script,
/// module, or microtask-driven entry as defined by `Runtime`.
///
/// # Safety
/// `handle` must be a valid pointer from `js_runtime_new`.
#[no_mangle]
pub unsafe extern "C" fn js_runtime_set_max_fuel(handle: *mut JsRuntimeHandle, fuel: u64) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        if handle.is_null() {
            return;
        }
        let h = unsafe { &mut *handle };
        h.runtime.set_max_fuel(fuel);
    }));
}

/// Requests interruption of the currently running script on `handle`.
///
/// This is thread-safe with respect to the runtime's evaluation thread: another
/// thread may call it while the runtime thread is blocked in eval. The handle
/// itself must remain alive (not freed) for the call. The interrupt flag is
/// cleared automatically at the start of the next top-level evaluation, or
/// explicitly with `js_runtime_clear_interrupt`.
///
/// # Safety
/// `handle` must be null or a valid pointer from `js_runtime_new` that has not
/// been freed.
#[no_mangle]
pub unsafe extern "C" fn js_runtime_interrupt(handle: *mut JsRuntimeHandle) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        if handle.is_null() {
            return;
        }
        let p = unsafe { ptr::addr_of!((*handle).interrupt) };
        unsafe { (*p).interrupt() };
    }));
}

/// Clears a pending interrupt request on `handle`.
///
/// # Safety
/// `handle` must be null or a valid pointer from `js_runtime_new` that has not
/// been freed.
#[no_mangle]
pub unsafe extern "C" fn js_runtime_clear_interrupt(handle: *mut JsRuntimeHandle) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        if handle.is_null() {
            return;
        }
        let p = unsafe { ptr::addr_of!((*handle).interrupt) };
        unsafe { (*p).clear() };
    }));
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use std::thread;

    fn last_error(handle: *mut JsRuntimeHandle) -> String {
        let p = unsafe { js_runtime_last_error(handle) };
        assert!(!p.is_null());
        unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned()
    }

    fn eval_utf8(handle: *mut JsRuntimeHandle, src: &str) -> (i32, String) {
        let mut buf = [0u8; 256];
        let mut len = 0usize;
        let status = unsafe {
            js_runtime_eval_to_utf8(
                handle,
                src.as_ptr(),
                src.len(),
                buf.as_mut_ptr(),
                buf.len(),
                &mut len,
            )
        };
        let out = if status == 0 {
            str::from_utf8(&buf[..len]).unwrap().to_string()
        } else {
            String::new()
        };
        (status, out)
    }

    #[test]
    fn c_abi_version_and_null_handling() {
        assert_eq!(js_engine_abi_version(), 1);
        assert_eq!(js_engine_abi_version(), JS_ENGINE_ABI_VERSION);

        let mut out = 0i32;
        let src = b"1 + 1;";
        assert_eq!(
            unsafe { js_runtime_eval_int32(ptr::null_mut(), src.as_ptr(), src.len(), &mut out) },
            -1
        );
        assert_eq!(
            unsafe {
                js_runtime_eval_to_utf8(
                    ptr::null_mut(),
                    src.as_ptr(),
                    src.len(),
                    ptr::null_mut(),
                    0,
                    ptr::null_mut(),
                )
            },
            -1
        );
        assert_eq!(unsafe { js_runtime_drain_microtasks(ptr::null_mut()) }, -1);
        assert_eq!(unsafe { js_runtime_gc_step(ptr::null_mut(), 1) }, -1);
        assert_eq!(
            unsafe { js_runtime_has_pending_microtasks(ptr::null()) },
            -1
        );
        unsafe {
            js_runtime_free(ptr::null_mut());
            js_runtime_clear_error(ptr::null_mut());
            js_runtime_set_max_heap_objects(ptr::null_mut(), 10);
            js_runtime_set_max_heap_bytes(ptr::null_mut(), 10);
            js_runtime_set_max_call_stack_depth(ptr::null_mut(), 10);
            js_runtime_set_max_fuel(ptr::null_mut(), 10);
            js_runtime_interrupt(ptr::null_mut());
            js_runtime_clear_interrupt(ptr::null_mut());
        }
        let empty = unsafe { js_runtime_last_error(ptr::null()) };
        assert!(!empty.is_null());
        assert_eq!(unsafe { CStr::from_ptr(empty) }.to_str().unwrap(), "");
    }

    #[test]
    fn c_abi_invalid_utf8_and_null_args_do_not_panic() {
        let rt = js_runtime_new();
        assert!(!rt.is_null());

        let bad = [0xffu8, 0xfe];
        let mut out = 0i32;
        assert_eq!(
            unsafe { js_runtime_eval_int32(rt, bad.as_ptr(), bad.len(), &mut out) },
            -1
        );
        assert!(last_error(rt).contains("UTF-8"));

        let src = b"1 + 1;";
        assert_eq!(
            unsafe { js_runtime_eval_int32(rt, ptr::null(), 0, &mut out) },
            -1
        );
        assert_eq!(
            unsafe { js_runtime_eval_int32(rt, src.as_ptr(), src.len(), ptr::null_mut()) },
            -1
        );
        let mut buf = [0u8; 16];
        let mut len = 0usize;
        assert_eq!(
            unsafe {
                js_runtime_eval_to_utf8(rt, src.as_ptr(), src.len(), ptr::null_mut(), 16, &mut len)
            },
            -1
        );
        assert_eq!(
            unsafe {
                js_runtime_eval_to_utf8(
                    rt,
                    src.as_ptr(),
                    src.len(),
                    buf.as_mut_ptr(),
                    16,
                    ptr::null_mut(),
                )
            },
            -1
        );
        assert_eq!(
            unsafe {
                js_runtime_eval_module_utf8(
                    rt,
                    ptr::null(),
                    c"m.mjs".as_ptr(),
                    src.as_ptr(),
                    src.len(),
                    buf.as_mut_ptr(),
                    buf.len(),
                    &mut len,
                )
            },
            -1
        );

        unsafe { js_runtime_free(rt) };
    }

    #[test]
    fn c_abi_eval_int32() {
        let rt = js_runtime_new();
        assert!(!rt.is_null());
        let src = b"const a = 20; const b = 22; a + b;";
        let mut out = 0i32;
        let status = unsafe { js_runtime_eval_int32(rt, src.as_ptr(), src.len(), &mut out) };
        assert_eq!(status, 0);
        assert_eq!(out, 42);
        unsafe { js_runtime_free(rt) };
    }

    #[test]
    fn c_abi_eval_int32_drains_microtasks() {
        let rt = js_runtime_new();
        assert!(!rt.is_null());
        let src = b"let v = 1; Promise.resolve().then(() => { v = 41; }); 0;";
        let mut out = 0i32;
        let status = unsafe { js_runtime_eval_int32(rt, src.as_ptr(), src.len(), &mut out) };
        assert_eq!(status, 0);
        assert_eq!(out, 0);
        let read = b"v;";
        let status = unsafe { js_runtime_eval_int32(rt, read.as_ptr(), read.len(), &mut out) };
        assert_eq!(status, 0);
        assert_eq!(out, 41);
        assert_eq!(unsafe { js_runtime_has_pending_microtasks(rt) }, 0);
        assert_eq!(last_error(rt), "");
        unsafe { js_runtime_free(rt) };
    }

    #[test]
    fn c_abi_last_error_syntax_and_runtime() {
        let rt = js_runtime_new();
        assert!(!rt.is_null());
        assert_eq!(last_error(rt), "");

        let (status, _) = eval_utf8(rt, "const = ;");
        assert_eq!(status, -2);
        let msg = last_error(rt);
        assert!(msg.contains("SyntaxError"), "unexpected error: {msg}");

        let (status, _) = eval_utf8(rt, "throw new TypeError('boom');");
        assert_eq!(status, -2);
        let msg = last_error(rt);
        assert!(
            msg.contains("TypeError") && msg.contains("boom"),
            "unexpected error: {msg}"
        );

        // Success clears the previous error.
        let (status, out) = eval_utf8(rt, "6 * 7;");
        assert_eq!(status, 0);
        assert_eq!(out, "42");
        assert_eq!(last_error(rt), "");

        // Clear error is idempotent.
        unsafe { js_runtime_clear_error(rt) };
        assert_eq!(last_error(rt), "");
        unsafe { js_runtime_free(rt) };
    }

    #[test]
    fn c_abi_fuel_limit_and_unlimited() {
        let rt = js_runtime_new();
        assert!(!rt.is_null());
        unsafe { js_runtime_set_max_fuel(rt, 500) };
        let (status, _) = eval_utf8(rt, "while (true) {}");
        assert_eq!(status, -2);
        assert!(last_error(rt).contains("interrupted"));

        unsafe { js_runtime_set_max_fuel(rt, 0) };
        let (status, out) = eval_utf8(rt, "21 * 2;");
        assert_eq!(status, 0);
        assert_eq!(out, "42");
        unsafe { js_runtime_free(rt) };
    }

    #[test]
    fn c_abi_interrupt_from_another_thread() {
        let rt = js_runtime_new();
        assert!(!rt.is_null());
        unsafe {
            js_runtime_set_max_fuel(rt, 0);
            js_runtime_interrupt(rt);
            js_runtime_clear_interrupt(rt);
        }
        // An interrupt requested before eval is cleared at top-level entry.
        let (status, out) = eval_utf8(rt, "1 + 1;");
        assert_eq!(status, 0);
        assert_eq!(out, "2");

        let done = Arc::new(AtomicBool::new(false));
        let done_thread = Arc::clone(&done);
        let addr = rt as usize;
        let thread = thread::spawn(move || {
            let handle = addr as *mut JsRuntimeHandle;
            while !done_thread.load(Ordering::Relaxed) {
                unsafe { js_runtime_interrupt(handle) };
                thread::yield_now();
            }
        });
        let (status, _) = eval_utf8(rt, "while (true) {}");
        done.store(true, Ordering::Relaxed);
        thread.join().unwrap();
        assert_eq!(status, -2);
        assert!(last_error(rt).contains("interrupted"));
        unsafe { js_runtime_free(rt) };
    }

    #[test]
    fn c_abi_call_stack_and_heap_limits() {
        let rt = js_runtime_new();
        assert!(!rt.is_null());

        unsafe { js_runtime_set_max_call_stack_depth(rt, 32) };
        let (status, out) = eval_utf8(
            rt,
            "function rec() { return rec(); } let ok = false; try { rec(); } catch (e) { ok = e instanceof RangeError; } ok;",
        );
        assert_eq!(status, 0);
        assert_eq!(out, "true");
        let (status, _) = eval_utf8(rt, "function rec() { return rec(); } rec();");
        assert_eq!(status, -2);
        assert!(last_error(rt).contains("RangeError") || last_error(rt).contains("call stack"));

        unsafe {
            js_runtime_set_max_call_stack_depth(rt, 0);
            js_runtime_set_max_heap_bytes(rt, 1);
        }
        let (status, _) = eval_utf8(
            rt,
            "let big = []; for (let i = 0; i < 10000; i++) big.push({ i });",
        );
        assert_eq!(status, -2);
        assert!(
            last_error(rt).contains("heap memory") || last_error(rt).contains("OutOfMemory"),
            "unexpected error: {}",
            last_error(rt)
        );

        // 0 disables both limits.
        unsafe {
            js_runtime_set_max_heap_bytes(rt, 0);
            js_runtime_set_max_heap_objects(rt, 0);
        }
        let (status, out) = eval_utf8(
            rt,
            "const small = []; for (let i = 0; i < 1000; i++) small.push({ i }); small.length;",
        );
        assert_eq!(status, 0, "unexpected error: {}", last_error(rt));
        assert_eq!(out, "1000");
        unsafe { js_runtime_free(rt) };
    }

    #[test]
    fn c_abi_eval_module_inline_source() {
        let rt = js_runtime_new();
        assert!(!rt.is_null());
        let src = b"export const x = 40; globalThis.answer = x + 2;";
        let mut buf = [0u8; 128];
        let mut len = 0usize;
        let referrer = c"";
        let specifier = c"inline-entry.mjs";
        let status = unsafe {
            js_runtime_eval_module_utf8(
                rt,
                referrer.as_ptr(),
                specifier.as_ptr(),
                src.as_ptr(),
                src.len(),
                buf.as_mut_ptr(),
                buf.len(),
                &mut len,
            )
        };
        assert_eq!(status, 0, "last error: {}", last_error(rt));
        assert!(str::from_utf8(&buf[..len]).is_ok());

        let (status, out) = eval_utf8(rt, "answer;");
        assert_eq!(status, 0);
        assert_eq!(out, "42");

        let bad = b"export const = ;";
        let mut need = 0usize;
        let status = unsafe {
            js_runtime_eval_module_utf8(
                rt,
                referrer.as_ptr(),
                c"bad.mjs".as_ptr(),
                bad.as_ptr(),
                bad.len(),
                buf.as_mut_ptr(),
                buf.len(),
                &mut need,
            )
        };
        assert_eq!(status, -2);
        assert!(
            last_error(rt).contains("SyntaxError"),
            "unexpected error: {}",
            last_error(rt)
        );
        unsafe { js_runtime_free(rt) };
    }

    #[test]
    fn c_abi_eval_utf8_microtasks_and_gc_step() {
        let rt = js_runtime_new();
        assert!(!rt.is_null());
        unsafe { js_runtime_set_max_heap_objects(rt, 100_000) };

        let src =
            br#"var out = ''; Promise.resolve('ok').then(v => { out = v; }); /(\w+)-(\d+)/i;"#;
        let mut buf = [0u8; 64];
        let mut len = 0usize;
        let status = unsafe {
            js_runtime_eval_to_utf8(
                rt,
                src.as_ptr(),
                src.len(),
                buf.as_mut_ptr(),
                buf.len(),
                &mut len,
            )
        };
        assert_eq!(status, 0);
        assert_eq!(str::from_utf8(&buf[..len]).unwrap(), "/(\\w+)-(\\d+)/i");

        let read_out = b"out;";
        let status2 = unsafe {
            js_runtime_eval_to_utf8(
                rt,
                read_out.as_ptr(),
                read_out.len(),
                buf.as_mut_ptr(),
                buf.len(),
                &mut len,
            )
        };
        assert_eq!(status2, 0);
        assert_eq!(str::from_utf8(&buf[..len]).unwrap(), "ok");

        let drained = unsafe { js_runtime_drain_microtasks(rt) };
        assert_eq!(drained, 0);

        // Buffer too small reports -4 and writes required length.
        let mut tiny = [0u8; 1];
        let mut need = 0usize;
        let status3 = unsafe {
            js_runtime_eval_to_utf8(
                rt,
                src.as_ptr(),
                src.len(),
                tiny.as_mut_ptr(),
                tiny.len(),
                &mut need,
            )
        };
        assert_eq!(status3, -4);
        assert_eq!(need, "/(\\w+)-(\\d+)/i".len());

        let mut finished = false;
        for _ in 0..10_000 {
            let step = unsafe { js_runtime_gc_step(rt, 8) };
            assert!(step == 0 || step == 1);
            if step == 1 {
                finished = true;
                break;
            }
        }
        assert!(finished);

        unsafe { js_runtime_free(rt) };
    }
}
