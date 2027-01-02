use js_vm::builtins::generator::ResumeMode;
use js_vm::{BufferHostHooks, HostHooks, JsValue, RealmId, Runtime, VmError};

fn make_rt() -> Runtime {
    Runtime::new(Box::new(BufferHostHooks::default()))
}

fn eval(rt: &mut Runtime, realm: RealmId, src: &str) -> JsValue {
    rt.eval_script(realm, src, false)
        .unwrap_or_else(|e| panic!("eval failed: {e:?} for {src}"))
}

fn eval_string(rt: &mut Runtime, realm: RealmId, src: &str) -> String {
    let val = eval(rt, realm, src);
    rt.format_value(val)
}

struct InterruptAfterHooks {
    checks: usize,
    limit: usize,
}

impl HostHooks for InterruptAfterHooks {
    fn console_log(&mut self, _line: &str) {}
    fn now_millis(&self) -> f64 {
        0.0
    }
    fn check_interrupt(&mut self) -> bool {
        self.checks += 1;
        self.checks >= self.limit
    }
}

fn assert_fuel_interrupt(name: &str, get_fn: &str, get_this: Option<&str>, get_args: &str) {
    let mut rt = make_rt();
    let realm = rt.default_realm();
    let func = eval(&mut rt, realm, get_fn);
    let this = get_this
        .map(|src| eval(&mut rt, realm, src))
        .unwrap_or(JsValue::UNDEFINED);
    let args = eval(&mut rt, realm, get_args);
    let arg_vec = rt
        .read_array_values(args)
        .unwrap_or_else(|| panic!("{name}: args must be an array"));
    rt.set_max_fuel(1);
    let res = rt.call_value(realm, func, this, &arg_vec);
    assert_eq!(
        res,
        Err(VmError::Interrupted),
        "{name} should be interrupted by fuel"
    );
}

#[test]
fn fuel_interrupts_long_builtins() {
    // Array.from over an array-like object.
    assert_fuel_interrupt(
        "Array.from array-like",
        "Array.from",
        None,
        "[{ length: 5000 }]",
    );

    // Array.from over a real array (native root-copy loop).
    assert_fuel_interrupt(
        "Array.from array",
        "Array.from",
        None,
        "[new Array(5000).fill(0)]",
    );

    // Array.from over a custom iterator (collect_iterable).
    assert_fuel_interrupt(
        "collect_iterable via Array.from",
        "Array.from",
        None,
        r#"[{ [Symbol.iterator]() { let i = 0; return { next() { return i < 5000 ? { value: i++, done: false } : { value: undefined, done: true }; } }; } }]"#,
    );

    // JSON.parse over a large array.
    assert_fuel_interrupt(
        "JSON.parse",
        "JSON.parse",
        None,
        r#"["[" + "1,".repeat(4999) + "1]"]"#,
    );

    // JSON.stringify over a large array.
    assert_fuel_interrupt(
        "JSON.stringify",
        "JSON.stringify",
        None,
        "[new Array(5000).fill(1)]",
    );

    // Array.prototype.fill.
    assert_fuel_interrupt(
        "Array.fill",
        "Array.prototype.fill",
        Some("new Array(5000).fill(0)"),
        "[1]",
    );

    // String.prototype.repeat and split.
    assert_fuel_interrupt(
        "String.repeat",
        "String.prototype.repeat",
        Some("'a'"),
        "[5000]",
    );
    assert_fuel_interrupt(
        "String.split",
        "String.prototype.split",
        Some("'a'.repeat(5000)"),
        "['']",
    );

    // Map / Set forEach loops.
    assert_fuel_interrupt(
        "Map.forEach",
        "Map.prototype.forEach",
        Some("(() => { const m = new Map(); for (let i = 0; i < 2100; i++) m.set(i, i); return m; })()"),
        "[() => {}]",
    );
    assert_fuel_interrupt(
        "Set.forEach",
        "Set.prototype.forEach",
        Some(
            "(() => { const s = new Set(); for (let i = 0; i < 2100; i++) s.add(i); return s; })()",
        ),
        "[() => {}]",
    );

    // Promise combinator loop.
    assert_fuel_interrupt(
        "Promise.all",
        "Promise.all",
        Some("Promise"),
        "[Array.from({ length: 5000 }, (_, i) => i)]",
    );

    // Array.prototype.sort default comparator.
    assert_fuel_interrupt(
        "Array.sort",
        "Array.prototype.sort",
        Some("Array.from({ length: 5000 }, (_, i) => 5000 - i)"),
        "[]",
    );

    // TypedArray.prototype.fill.
    assert_fuel_interrupt(
        "TypedArray.fill",
        "Uint8Array.prototype.fill",
        Some("new Uint8Array(5000)"),
        "[1]",
    );
}

#[test]
fn limit_enforcement_survives_stress_gc() {
    let mut rt = make_rt();
    rt.set_stress_gc(true);
    let realm = rt.default_realm();

    // Fuel interruption while every safepoint runs a full GC.
    let from = eval(&mut rt, realm, "Array.from");
    let src = eval(&mut rt, realm, "({ length: 5000 })");
    rt.set_max_fuel(1);
    assert_eq!(
        rt.call_value(realm, from, JsValue::UNDEFINED, &[src]),
        Err(VmError::Interrupted)
    );

    // Heap budget / GC behavior under stress GC.
    let mut rt = make_rt();
    rt.set_stress_gc(true);
    let realm = rt.default_realm();
    let baseline = rt.approx_heap_bytes();
    rt.set_max_heap_bytes(Some(baseline + 16 * 1024));
    let err = rt
        .eval_script(realm, "new Uint8Array(128 * 1024);", false)
        .unwrap_err();
    assert_eq!(err, VmError::OutOfMemory);

    let mut rt = make_rt();
    rt.set_stress_gc(true);
    let realm = rt.default_realm();
    eval(
        &mut rt,
        realm,
        "function churn() { for (let i = 0; i < 12; i++) { let b = new ArrayBuffer(100 * 1024); b.byteLength; } }",
    );
    let baseline = rt.approx_heap_bytes();
    rt.set_max_heap_bytes(Some(baseline + 300 * 1024));
    let res = rt.eval_script(realm, "churn(); 'ok';", false);
    assert!(res.is_ok(), "stress GC churn failed: {res:?}");

    // JSON parser and clone cleanup under stress GC.
    let mut rt = make_rt();
    rt.set_stress_gc(true);
    let realm = rt.default_realm();
    let val = eval(
        &mut rt,
        realm,
        r#"JSON.parse('{"a":[1,2,3],"b":{"c":"x"}}').a[1]"#,
    );
    assert_eq!(rt.format_value(val), "2");
    let cloned = eval(
        &mut rt,
        realm,
        "structuredClone({ a: [1, 2], b: new ArrayBuffer(8) }).a[0]",
    );
    assert_eq!(rt.format_value(cloned), "1");
}

#[test]
fn unlimited_fuel_still_polls_interrupt_hook_inside_builtins() {
    let mut rt = make_rt();
    let realm = rt.default_realm();
    let arr = eval(&mut rt, realm, "new Array(5000).fill(0)");
    let fill = eval(&mut rt, realm, "Array.prototype.fill");
    rt.hooks = Box::new(InterruptAfterHooks {
        checks: 0,
        limit: 2,
    });
    rt.set_max_fuel(0);
    let res = rt.call_value(realm, fill, arr, &[JsValue::from_int32(1)]);
    assert_eq!(res, Err(VmError::Interrupted));
}

#[test]
fn regex_fuel_interrupt_and_step_limit() {
    // Fuel interrupts a long PikeVM match.
    let mut rt = make_rt();
    let realm = rt.default_realm();
    let re = eval(&mut rt, realm, "/a+b/");
    let input = eval(&mut rt, realm, "'a'.repeat(50000)");
    let test_fn = eval(&mut rt, realm, "RegExp.prototype.test");
    rt.set_max_fuel(1);
    let res = rt.call_value(realm, test_fn, re, &[input]);
    assert_eq!(res, Err(VmError::Interrupted));

    // Interrupt hook with unlimited fuel interrupts regex execution too.
    let mut rt = make_rt();
    let realm = rt.default_realm();
    let re = eval(&mut rt, realm, "/a+b/");
    let input = eval(&mut rt, realm, "'a'.repeat(50000)");
    let test_fn = eval(&mut rt, realm, "RegExp.prototype.test");
    rt.hooks = Box::new(InterruptAfterHooks {
        checks: 0,
        limit: 1,
    });
    rt.set_max_fuel(0);
    let res = rt.call_value(realm, test_fn, re, &[input]);
    assert_eq!(res, Err(VmError::Interrupted));

    // Global string regex loop ticks per match.
    let mut rt = make_rt();
    let realm = rt.default_realm();
    let split_fn = eval(&mut rt, realm, "String.prototype.split");
    let input = eval(&mut rt, realm, "'a,'.repeat(2000)");
    let re = eval(&mut rt, realm, "/,/g");
    rt.set_max_fuel(1);
    let res = rt.call_value(realm, split_fn, input, &[re]);
    assert_eq!(res, Err(VmError::Interrupted));

    // Existing step-limit RangeError is preserved when fuel is unlimited.
    let mut rt = make_rt();
    let realm = rt.default_realm();
    rt.set_max_fuel(0);
    let out = eval_string(
        &mut rt,
        realm,
        r#"
        var r = "none";
        try { /(a+)+b\1/.test("a".repeat(40) + "c"); }
        catch (e) { r = e.name; }
        r;
        "#,
    );
    assert_eq!(out, "RangeError");
}

#[test]
fn microtask_drain_fuel_reset_chain_bound_and_pending_interrupt() {
    // Leftover top-level fuel is reset once when drain starts at top level.
    let mut rt = make_rt();
    let realm = rt.default_realm();
    rt.set_max_fuel(120);
    eval(
        &mut rt,
        realm,
        r#"
        globalThis.ran = 0;
        queueMicrotask(() => {
            let i = 0;
            while (i < 60) i++;
            globalThis.ran = 1;
        });
        let n = 0;
        while (n < 80) n++;
        "#,
    );
    let drained = rt.drain_microtasks(realm).expect("drain should reset fuel");
    assert_eq!(drained, 1);
    assert_eq!(eval_string(&mut rt, realm, "globalThis.ran"), "1");

    // Two microtasks share one drain budget, so the chain is bounded.
    let mut rt = make_rt();
    let realm = rt.default_realm();
    eval(
        &mut rt,
        realm,
        r#"
        globalThis.count = 0;
        queueMicrotask(() => { let i = 0; while (i < 60) i++; globalThis.count++; });
        queueMicrotask(() => { let i = 0; while (i < 60) i++; globalThis.count++; });
        "#,
    );
    rt.set_max_fuel(100);
    let res = rt.drain_microtasks(realm);
    assert_eq!(res, Err(VmError::Interrupted));

    // A pending atomic interrupt is not cleared by drain_microtasks.
    let mut rt = make_rt();
    let realm = rt.default_realm();
    eval(
        &mut rt,
        realm,
        r#"
        globalThis.ran = 0;
        queueMicrotask(() => { globalThis.ran = 1; });
        "#,
    );
    rt.interrupt.interrupt();
    assert_eq!(rt.drain_microtasks(realm), Err(VmError::Interrupted));
    assert!(rt.has_pending_microtasks_for(realm));
    rt.interrupt.clear();
    assert_eq!(rt.drain_microtasks(realm), Ok(1));
    assert_eq!(eval_string(&mut rt, realm, "globalThis.ran"), "1");
}

#[test]
fn generator_and_async_resume_respect_call_depth_limit() {
    let mut rt = make_rt();
    let realm = rt.default_realm();
    let gen_val = eval(&mut rt, realm, "function* g() { yield 1; return 2; } g();");
    let gen_id = gen_val.as_object().expect("generator object");
    rt.set_max_call_stack_depth(0);
    let err = rt
        .resume_generator(realm, gen_id, ResumeMode::Next(JsValue::UNDEFINED))
        .expect_err("generator resume must respect call stack depth");
    assert!(
        matches!(&err, VmError::RangeError(msg) if msg.contains("call stack")),
        "unexpected error: {err:?}"
    );
    // The failed resume must leave the generator resumable.
    rt.set_max_call_stack_depth(1024);
    let res = rt
        .resume_generator(realm, gen_id, ResumeMode::Next(JsValue::UNDEFINED))
        .expect("generator should resume after depth limit is raised");
    let res_obj = res.as_object().expect("iter result object");
    let value = rt
        .get_object_prop_str(realm, res_obj, "value")
        .expect("value property");
    assert_eq!(rt.format_value(value), "1");

    // Async frame resume depth check.
    let mut rt = make_rt();
    let realm = rt.default_realm();
    let _ = eval(
        &mut rt,
        realm,
        "globalThis.ap = (async function () { await 1; return 2; })();",
    );
    assert!(rt.has_pending_microtasks_for(realm));
    rt.set_max_call_stack_depth(0);
    let err = rt
        .drain_microtasks(realm)
        .expect_err("async resume must respect call stack depth");
    assert!(
        matches!(&err, VmError::RangeError(msg) if msg.contains("call stack")),
        "unexpected error: {err:?}"
    );
    rt.set_max_call_stack_depth(1024);
    assert_eq!(eval_string(&mut rt, realm, "1 + 1"), "2");
}

#[test]
fn heap_budget_oom_prechecks_and_gc_recovery() {
    let cases: [(&str, &str); 4] = [
        ("Uint8Array", "new Uint8Array(128 * 1024);"),
        ("ArrayBuffer", "new ArrayBuffer(128 * 1024);"),
        ("Array(n)", "new Array(100000);"),
        ("String.repeat", "'a'.repeat(100000);"),
    ];
    for (name, src) in cases {
        let mut rt = make_rt();
        let realm = rt.default_realm();
        let baseline = rt.approx_heap_bytes();
        rt.set_max_heap_bytes(Some(baseline + 16 * 1024));
        let err = rt.eval_script(realm, src, false).unwrap_err();
        assert_eq!(err, VmError::OutOfMemory, "{name} should OOM");
    }

    // structuredClone of an ArrayBuffer prechecks bytes before cloning.
    let mut rt = make_rt();
    let realm = rt.default_realm();
    let buf = eval(&mut rt, realm, "new ArrayBuffer(64 * 1024)");
    let clone_fn = eval(&mut rt, realm, "structuredClone");
    let baseline = rt.approx_heap_bytes();
    rt.set_max_heap_bytes(Some(baseline + 16 * 1024));
    let res = rt.call_value(realm, clone_fn, JsValue::UNDEFINED, &[buf]);
    assert_eq!(res, Err(VmError::OutOfMemory));

    // Dead large buffers are reclaimed inside ensure_heap_bytes instead of OOM.
    let mut rt = make_rt();
    let realm = rt.default_realm();
    eval(
        &mut rt,
        realm,
        "function churn() { for (let i = 0; i < 12; i++) { let b = new ArrayBuffer(100 * 1024); b.byteLength; } }",
    );
    let baseline = rt.approx_heap_bytes();
    rt.set_max_heap_bytes(Some(baseline + 300 * 1024));
    let res = rt.eval_script(realm, "churn(); 'ok';", false);
    assert!(
        res.is_ok(),
        "GC should reclaim dead buffers under byte budget: {res:?}"
    );
    assert_eq!(rt.format_value(res.unwrap()), "ok");
}

#[test]
fn huge_allocations_fail_fast_without_abort() {
    let mut rt = make_rt();
    let realm = rt.default_realm();
    let out = eval_string(
        &mut rt,
        realm,
        r#"
        const results = [];
        function check(name, fn) {
            try { fn(); results.push(name + ":none"); }
            catch (e) { results.push(name + ":" + e.name); }
        }
        check("array", () => new Array(1e12));
        check("buffer", () => new ArrayBuffer(1e12));
        check("u8", () => new Uint8Array(1e12));
        check("repeat", () => "a".repeat(1e12));
        check("pad", () => "a".padStart(1e12, "x"));
        check("asIntN", () => BigInt.asIntN(1e12, 1n));
        check("pow", () => 2n ** 1000000000n);
        check("bigparse", () => BigInt("9".repeat(20000)));
        results.join(",");
        "#,
    );
    assert_eq!(
        out,
        "array:RangeError,buffer:RangeError,u8:RangeError,repeat:RangeError,pad:RangeError,asIntN:RangeError,pow:RangeError,bigparse:RangeError"
    );
}

#[test]
fn parser_json_and_clone_depth_limits_return_errors() {
    let mut rt = make_rt();
    let realm = rt.default_realm();

    // Moderate nesting parses and compiles.
    let moderate = format!("{}1{};", "(".repeat(100), ")".repeat(100));
    assert!(rt.eval_script(realm, &moderate, false).is_ok());
    let moderate_arr = format!("{}0{};", "[".repeat(60), "]".repeat(60));
    assert!(rt.eval_script(realm, &moderate_arr, false).is_ok());

    // Deep parser nesting returns SyntaxError without overflowing the stack.
    for (open, close) in [("(", ")"), ("[", "]"), ("{", "}")] {
        let deep = format!("{}0{};", open.repeat(600), close.repeat(600));
        let err = rt
            .eval_script(realm, &deep, false)
            .expect_err("deep nesting must fail");
        match err {
            VmError::SyntaxError(msg) => assert!(
                msg.contains("maximum parser nesting depth exceeded"),
                "unexpected parser error: {msg}"
            ),
            other => panic!("unexpected error for deep parser input: {other:?}"),
        }
    }

    // JSON.parse / JSON.stringify depth limits.
    let deep_json = format!("{}0{}", "[".repeat(600), "]".repeat(600));
    let parse_result = eval_string(
        &mut rt,
        realm,
        &format!(
            "var r = 'none'; try {{ JSON.parse('{deep_json}'); }} catch (e) {{ r = e.name; }} r;"
        ),
    );
    assert_eq!(parse_result, "SyntaxError");

    let stringify_result = eval_string(
        &mut rt,
        realm,
        r#"
        var r = "none";
        try {
            let v = 0;
            for (let i = 0; i < 600; i++) v = [v];
            JSON.stringify(v);
        } catch (e) { r = e.name; }
        r;
        "#,
    );
    assert_eq!(stringify_result, "RangeError");

    // structuredClone depth limit.
    let clone_result = eval_string(
        &mut rt,
        realm,
        r#"
        var r = "none";
        try {
            let v = 0;
            for (let i = 0; i < 600; i++) v = [v];
            structuredClone(v);
        } catch (e) { r = e.name; }
        r;
        "#,
    );
    assert_eq!(clone_result, "RangeError");
}
