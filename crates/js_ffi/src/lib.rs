use std::slice;
use std::str;

use js_vm::{Runtime, StdoutHostHooks};

/// Opaque C handle to a JS engine runtime instance.
pub struct JsRuntimeHandle {
    runtime: Runtime,
}

/// Allocates a new JS runtime with default builtins.
#[no_mangle]
pub extern "C" fn js_runtime_new() -> *mut JsRuntimeHandle {
    let handle = Box::new(JsRuntimeHandle {
        runtime: Runtime::new(Box::new(StdoutHostHooks)),
    });
    Box::into_raw(handle)
}

/// Frees a JS runtime handle allocated by `js_runtime_new`.
///
/// # Safety
/// `handle` must either be null or a valid pointer returned by `js_runtime_new`
/// that has not already been freed.
#[no_mangle]
pub unsafe extern "C" fn js_runtime_free(handle: *mut JsRuntimeHandle) {
    if !handle.is_null() {
        drop(unsafe { Box::from_raw(handle) });
    }
}

/// Evaluates UTF-8 JS source and writes an `i32` result to `out_value`.
///
/// Returns `0` on success, `-1` on null/invalid input, `-2` on JS error,
/// or `-3` if the script result is not an integer/numeric value.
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
    if handle.is_null() || src_ptr.is_null() || out_value.is_null() {
        return -1;
    }
    let bytes = unsafe { slice::from_raw_parts(src_ptr, src_len) };
    let Ok(src) = str::from_utf8(bytes) else {
        return -1;
    };
    let rt = unsafe { &mut (*handle).runtime };
    let realm = rt.default_realm();
    let val = match rt.eval_script(realm, src, false) {
        Ok(v) => v,
        Err(_) => return -2,
    };
    if let Some(i) = val.as_int32() {
        unsafe { *out_value = i };
        0
    } else if let Some(n) = val.as_f64() {
        if n.is_finite() {
            unsafe { *out_value = n as i32 };
            0
        } else {
            -3
        }
    } else {
        -3
    }
}

/// Evaluates UTF-8 JS source, drains pending microtasks, and writes the formatted
/// UTF-8 result into `out_buf` (up to `out_cap` bytes). Always writes the full
/// required byte length to `out_len` on success or buffer-too-small.
///
/// Returns `0` on success, `-1` on null/invalid input, `-2` on JS error,
/// or `-4` if `out_cap` is smaller than the formatted result.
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
    if handle.is_null() || src_ptr.is_null() || out_len.is_null() {
        return -1;
    }
    if out_cap > 0 && out_buf.is_null() {
        return -1;
    }
    let bytes = unsafe { slice::from_raw_parts(src_ptr, src_len) };
    let Ok(src) = str::from_utf8(bytes) else {
        return -1;
    };
    let rt = unsafe { &mut (*handle).runtime };
    let realm = rt.default_realm();
    let val = match rt.eval_script(realm, src, false) {
        Ok(v) => v,
        Err(_) => return -2,
    };
    if rt.drain_microtasks(realm).is_err() {
        return -2;
    }
    let formatted = rt.format_value(val);
    let out_bytes = formatted.as_bytes();
    unsafe { *out_len = out_bytes.len() };
    if out_bytes.len() > out_cap {
        return -4;
    }
    if !out_bytes.is_empty() {
        let dst = unsafe { slice::from_raw_parts_mut(out_buf, out_bytes.len()) };
        dst.copy_from_slice(out_bytes);
    }
    0
}

/// Drains queued microtasks (Promises / `async`/`await`) on the default realm.
///
/// Returns the number of executed microtasks (`>= 0`), `-1` if `handle` is null,
/// or `-2` if execution raised an uncaught error.
///
/// # Safety
/// `handle` must be a valid pointer from `js_runtime_new`.
#[no_mangle]
pub unsafe extern "C" fn js_runtime_drain_microtasks(handle: *mut JsRuntimeHandle) -> i32 {
    if handle.is_null() {
        return -1;
    }
    let rt = unsafe { &mut (*handle).runtime };
    let realm = rt.default_realm();
    match rt.drain_microtasks(realm) {
        Ok(n) => i32::try_from(n).unwrap_or(i32::MAX),
        Err(_) => -2,
    }
}

/// Advances incremental Tri-Color Mark & Sweep GC by `work_budget` nodes.
///
/// Returns `1` when a full GC cycle finished, `0` when more steps remain,
/// or `-1` if `handle` is null.
///
/// # Safety
/// `handle` must be a valid pointer from `js_runtime_new`.
#[no_mangle]
pub unsafe extern "C" fn js_runtime_gc_step(
    handle: *mut JsRuntimeHandle,
    work_budget: usize,
) -> i32 {
    if handle.is_null() {
        return -1;
    }
    let rt = unsafe { &mut (*handle).runtime };
    i32::from(rt.gc_step(work_budget))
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
    if handle.is_null() {
        return;
    }
    let rt = unsafe { &mut (*handle).runtime };
    let opt = if limit == 0 { None } else { Some(limit) };
    rt.set_max_heap_objects(opt);
}

#[cfg(test)]
mod tests {
    use super::*;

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
