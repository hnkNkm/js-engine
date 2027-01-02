use js_vm::{BufferHostHooks, JsValue, RealmId, Runtime, VmError};

fn make_rt() -> Runtime {
    Runtime::new(Box::new(BufferHostHooks::default()))
}

fn eval(rt: &mut Runtime, realm: RealmId, src: &str) -> JsValue {
    rt.eval_script(realm, src, false)
        .unwrap_or_else(|e| panic!("eval failed: {} for {src}", rt.format_error(&e)))
}

#[test]
fn map_and_set_payloads_contribute_to_approx_heap_bytes() {
    let mut rt = make_rt();
    let realm = rt.default_realm();
    let baseline = rt.approx_heap_bytes();
    eval(
        &mut rt,
        realm,
        "globalThis.m = new Map(); for (let i = 0; i < 1000; i++) globalThis.m.set(i, i * 2);",
    );
    let after_map = rt.approx_heap_bytes();
    assert!(
        after_map.saturating_sub(baseline) >= 1000 * 32,
        "Map payload not accounted: baseline={baseline} after={after_map}"
    );

    let map_only_baseline = rt.approx_heap_bytes();
    eval(
        &mut rt,
        realm,
        "globalThis.s = new Set(); for (let i = 0; i < 1000; i++) globalThis.s.add(i);",
    );
    let after_set = rt.approx_heap_bytes();
    assert!(
        after_set.saturating_sub(map_only_baseline) >= 1000 * 24,
        "Set payload not accounted: baseline={map_only_baseline} after={after_set}"
    );

    // Releasing the collections lets GC reclaim their payload estimates.
    let before_release = rt.approx_heap_bytes();
    eval(&mut rt, realm, "globalThis.m = null; globalThis.s = null;");
    rt.collect_garbage();
    let after_release = rt.approx_heap_bytes();
    assert!(
        after_release < before_release,
        "releasing Map/Set did not reduce estimate: before={before_release} after={after_release}"
    );
}

#[test]
fn map_and_set_growth_triggers_byte_budget() {
    for (name, src) in [
        (
            "Map",
            "const m = new Map(); for (let i = 0; i < 20000; i++) m.set(i, i); globalThis.m = m;",
        ),
        (
            "Set",
            "const s = new Set(); for (let i = 0; i < 20000; i++) s.add(i); globalThis.s = s;",
        ),
    ] {
        let mut rt = make_rt();
        let realm = rt.default_realm();
        let baseline = rt.approx_heap_bytes();
        rt.set_max_heap_bytes(Some(baseline + 16 * 1024));
        let err = rt.eval_script(realm, src, false).unwrap_err();
        assert_eq!(err, VmError::OutOfMemory, "{name} growth should OOM");
    }
}

#[test]
fn structured_clone_map_and_set_precheck_payload_bytes() {
    for (name, setup) in [
        (
            "Map",
            "const m = new Map(); for (let i = 0; i < 1000; i++) m.set(i, i); m;",
        ),
        (
            "Set",
            "const s = new Set(); for (let i = 0; i < 1000; i++) s.add(i); s;",
        ),
    ] {
        let mut rt = make_rt();
        let realm = rt.default_realm();
        let value = eval(&mut rt, realm, setup);
        let clone_fn = eval(&mut rt, realm, "structuredClone");
        let baseline = rt.approx_heap_bytes();
        rt.set_max_heap_bytes(Some(baseline + 1024));
        let res = rt.call_value(realm, clone_fn, JsValue::UNDEFINED, &[value]);
        assert_eq!(res, Err(VmError::OutOfMemory), "{name} clone should OOM");
    }
}
