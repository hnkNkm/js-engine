use js_vm::{BufferHostHooks, HostHooks, JsValue, Runtime, VmError};

#[test]
fn global_this_unification_and_reference_error() {
    let mut rt = Runtime::new(Box::new(BufferHostHooks::default()));
    let realm = rt.default_realm();

    let res = rt
        .eval_script(
            realm,
            r#"
            const hasObj = typeof globalThis.Object === 'function';
            const samePromise = globalThis.Promise === Promise;
            const undefType = typeof definitelyMissingVar;
            var hoisted;
            const hoistedVal = hoisted;
            let caught = false;
            try {
                const x = definitelyMissingVar;
            } catch (e) {
                caught = e instanceof ReferenceError;
            }
            let backing = 10;
            Object.defineProperty(globalThis, 'dynProp', {
                get() { return backing; },
                set(v) { backing = v * 2; },
                configurable: true,
            });
            dynProp = 21;
            const dynAfter = dynProp;
            [hasObj, samePromise, undefType, hoistedVal === undefined, caught, dynAfter].join(',');
            "#,
            false,
        )
        .expect("script should succeed");
    assert_eq!(rt.format_value(res), "true,true,undefined,true,true,42");
}

#[test]
fn wide_locals_and_upvalues_over_300() {
    let mut src = String::from("(function() {\n");
    for i in 0..320 {
        src.push_str(&format!("  const v{i} = {i};\n"));
    }
    src.push_str("  const sumFn = () => {\n    let s = 0;\n");
    for i in 0..320 {
        src.push_str(&format!("    s += v{i};\n"));
    }
    src.push_str("    return s;\n  };\n  return sumFn();\n})();");

    for stress in [false, true] {
        let mut rt = Runtime::new(Box::new(BufferHostHooks::default()));
        rt.set_stress_gc(stress);
        let realm = rt.default_realm();
        let val = rt.eval_script(realm, &src, false).expect("wide locals ok");
        assert_eq!(rt.format_value(val), "51040", "stress={stress}");
    }
}

#[test]
fn new_target_and_error_subclass() {
    let mut rt = Runtime::new(Box::new(BufferHostHooks::default()));
    let realm = rt.default_realm();

    let val = rt
        .eval_script(
            realm,
            r#"
            let lastNt = null;
            function Check() {
                const arrow = () => new.target;
                lastNt = arrow();
            }
            Check();
            const direct = lastNt === Check;
            new Check();
            const constructed = lastNt === Check;

            class MyError extends Error {
                constructor(msg, code) {
                    super(msg);
                    this.name = 'MyError';
                    this.code = code;
                }
            }
            const err = new MyError('oops', 42);
            const isMy = err instanceof MyError;
            const isErr = err instanceof Error;
            const hasStack = typeof err.stack === 'string' && err.stack.includes('Error');

            class Base {}
            class Sub extends Base {}
            const subProtoOk = Object.getPrototypeOf(Sub) === Base;

            [direct, constructed, isMy, isErr, err.code, hasStack, subProtoOk].join(',');
            "#,
            false,
        )
        .expect("new.target and subclassing");
    assert_eq!(rt.format_value(val), "false,true,true,true,42,true,true");
}

struct ModuleTestHooks;

impl HostHooks for ModuleTestHooks {
    fn console_log(&mut self, _line: &str) {}
    fn now_millis(&self) -> f64 {
        0.0
    }
    fn resolve_module(&mut self, referrer: &str, specifier: &str) -> Option<String> {
        if specifier == "./dep.js" && referrer == "https://example.test/main.js" {
            Some("https://example.test/dep.js".into())
        } else {
            None
        }
    }
}

#[test]
fn import_meta_url_and_resolve() {
    let mut rt = Runtime::new(Box::new(ModuleTestHooks));
    rt.set_stress_gc(true);
    let realm = rt.default_realm();
    let ns = rt
        .eval_module(
            realm,
            "",
            "https://example.test/main.js",
            Some("export const u = import.meta.url; export const r = import.meta.resolve('./dep.js');"),
            false,
        )
        .expect("module eval ok");
    let u = rt.get_object_prop_str(realm, ns, "u").unwrap();
    let r = rt.get_object_prop_str(realm, ns, "r").unwrap();
    assert_eq!(rt.format_value(u), "https://example.test/main.js");
    assert_eq!(rt.format_value(r), "https://example.test/dep.js");
}

#[test]
fn builtins_descriptors_create_is_view_async_iterator() {
    let mut rt = Runtime::new(Box::new(BufferHostHooks::default()));
    let realm = rt.default_realm();

    let val = rt
        .eval_script(
            realm,
            r#"
            const proto = { greet() { return 'hi'; } };
            const obj = Object.create(proto, {
                a: { value: 7, enumerable: true, writable: true, configurable: true },
                b: { get() { return 9; }, enumerable: false, configurable: true },
            });
            const descs = Object.getOwnPropertyDescriptors(obj);
            const aOk = descs.a.value === 7 && descs.a.enumerable === true;
            const bOk = typeof descs.b.get === 'function' && descs.b.enumerable === false;
            const ab = new ArrayBuffer(8);
            const u8 = new Uint8Array(ab);
            const dv = new DataView(ab);
            const viewsOk = ArrayBuffer.isView(u8) && ArrayBuffer.isView(dv) && !ArrayBuffer.isView(ab);
            const asyncIterOk = typeof Symbol.asyncIterator === 'symbol';
            [obj.greet(), aOk, bOk, viewsOk, asyncIterOk].join(',');
            "#,
            false,
        )
        .expect("builtins ok");
    assert_eq!(rt.format_value(val), "hi,true,true,true,true");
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

#[test]
fn execution_guards_stack_interrupt_oom_and_rejections() {
    // Call stack depth guard produces catchable RangeError.
    let mut rt = Runtime::new(Box::new(BufferHostHooks::default()));
    rt.set_max_call_stack_depth(32);
    let realm = rt.default_realm();
    let res = rt
        .eval_script(
            realm,
            "function rec() { return rec(); } let ok = false; try { rec(); } catch (e) { ok = e instanceof RangeError; } ok;",
            false,
        )
        .expect("caught stack overflow");
    assert_eq!(rt.format_value(res), "true");

    // Wall-clock interrupt hook stops infinite loop with unlimited fuel.
    let mut rt = Runtime::new(Box::new(InterruptAfterHooks {
        checks: 0,
        limit: 2,
    }));
    rt.set_max_fuel(0);
    let realm = rt.default_realm();
    let err = rt
        .eval_script(realm, "while (true) {}", false)
        .expect_err("should interrupt");
    assert_eq!(err, VmError::Interrupted);

    // Byte heap limit reports OutOfMemory.
    let mut rt = Runtime::new(Box::new(BufferHostHooks::default()));
    let realm = rt.default_realm();
    let baseline = rt.approx_heap_bytes();
    rt.set_max_heap_bytes(Some(baseline + 16 * 1024));
    let err = rt
        .eval_script(realm, "const b = new ArrayBuffer(128 * 1024);", false)
        .expect_err("should OOM");
    assert_eq!(err, VmError::OutOfMemory);

    // Unhandled promise rejection tracker fires with handled=false, then handled=true.
    let mut rt = Runtime::new(Box::new(BufferHostHooks::default()));
    let realm = rt.default_realm();
    let tracker = rt
        .eval_script(
            realm,
            "const events = []; function track(_p, r, h) { events.push(String(r) + ':' + h); } track;",
            false,
        )
        .expect("tracker fn");
    rt.set_promise_rejection_tracker(realm, tracker);
    let val = rt
        .eval_script(
            realm,
            "const p = Promise.reject('boom'); p.catch(() => {}); events.join(',');",
            false,
        )
        .expect("rejection script");
    assert_eq!(rt.format_value(val), "boom:false,boom:true");
    // Ensure JsValue is referenced cleanly.
    assert!(tracker != JsValue::UNDEFINED);
}

#[test]
fn typed_array_set_fn_elem_regexp_and_global_lexical_shadowing() {
    let mut rt = Runtime::new(Box::new(BufferHostHooks::default()));
    let realm = rt.default_realm();
    let val = rt
        .eval_script(
            realm,
            r#"
            // TypedArray.set from TypedArray (including overlapping buffer)
            const a = new Uint8Array([1, 2, 3, 4]);
            const b = new Uint8Array(6);
            b.set(a, 1);
            b.set(b.subarray(1, 3), 3);

            // Computed property get/set on function
            function Foo() {}
            const k = 'BAR';
            Foo[k] = 123;
            const fnPropOk = Foo.BAR === 123 && Foo[k] === 123;

            // RegExp \xHH escapes and lookahead
            const ctrlOk = !/[^\x20-\x7E]/.test('text/plain');
            const grouped = '1234567'.replace(/\B(?=(\d{3})+(?!\d))/g, ',');

            // Top-level const shadows read-only globalThis getter
            Object.defineProperty(globalThis, 'roHost', {
                get() { return 'HOST'; },
                configurable: true,
            });
            [b.join(','), fnPropOk, ctrlOk, grouped].join('|');
            "#,
            false,
        )
        .expect("script ok");
    assert_eq!(rt.format_value(val), "0,1,2,1,2,0|true|true|1,234,567");

    let shadowed = rt
        .eval_script(realm, "const roHost = 'LEX'; roHost;", false)
        .expect("shadow ok");
    assert_eq!(rt.format_value(shadowed), "LEX");
    let host_still = rt
        .eval_script(realm, "globalThis.roHost;", false)
        .expect("host getter ok");
    assert_eq!(rt.format_value(host_still), "HOST");
}

#[test]
fn promise_then_forwards_rejection_without_unhandled_event() {
    let mut rt = Runtime::new(Box::new(BufferHostHooks::default()));
    let realm = rt.default_realm();
    let tracker = rt
        .eval_script(
            realm,
            "const seen = []; function t(_p, r, h) { seen.push(String(r) + ':' + h); } t;",
            false,
        )
        .expect("tracker");
    rt.set_promise_rejection_tracker(realm, tracker);
    let res = rt
        .eval_script(
            realm,
            "Promise.reject('e').then(x => x).catch(() => 'ok');",
            false,
        )
        .expect("chain");
    let _ = res;
    rt.drain_microtasks(realm).expect("drain");
    let out = rt
        .eval_script(realm, "seen.join(',');", false)
        .expect("seen");
    assert_eq!(rt.format_value(out), "e:false,e:true");
}

#[test]
fn eval_module_source_override_recompiles_fresh_source() {
    let mut rt = Runtime::new(Box::new(BufferHostHooks::default()));
    let realm = rt.default_realm();
    let ns1 = rt
        .eval_module(
            realm,
            "",
            "https://example.test/m.js",
            Some("export const v = 1;"),
            false,
        )
        .expect("first module");
    let v1 = rt.get_object_prop_str(realm, ns1, "v").unwrap();
    assert_eq!(rt.format_value(v1), "1");
    let ns2 = rt
        .eval_module(
            realm,
            "",
            "https://example.test/m.js",
            Some("export const v = 2;"),
            false,
        )
        .expect("second module");
    let v2 = rt.get_object_prop_str(realm, ns2, "v").unwrap();
    assert_eq!(rt.format_value(v2), "2");
}

#[test]
fn script_var_inside_try_catch_and_blocks_hoists_to_global() {
    let mut rt = Runtime::new(Box::new(BufferHostHooks::default()));
    let realm = rt.default_realm();
    let val = rt
        .eval_script(
            realm,
            r#"
            try { var insideTry = 'ok'; } catch (e) { var insideTry = 'err'; }
            if (true) { var insideIf = 42; }
            for (var i = 0; i < 3; i++) {}
            [insideTry, insideIf, i, globalThis.insideTry].join('|');
            "#,
            false,
        )
        .expect("script ok");
    assert_eq!(rt.format_value(val), "ok|42|3|ok");
}

#[test]
fn reflect_on_array_backing_props_substr_and_instanceof() {
    let mut rt = Runtime::new(Box::new(BufferHostHooks::default()));
    let realm = rt.default_realm();
    let val = rt
        .eval_script(
            realm,
            r#"
            const base = [10, 20];
            Object.defineProperty(base, 'item', {
                configurable: true,
                enumerable: false,
                value(i) { return this[i]; },
            });
            Object.defineProperty(base, 'tag', {
                configurable: true,
                enumerable: false,
                get() { return this.length * 2; },
            });
            const p = new Proxy(base, {
                get(target, prop, receiver) {
                    return Reflect.get(target, prop, receiver);
                },
                has(target, prop) {
                    return Reflect.has(target, prop);
                },
            });
            const reflectGetFn = typeof Reflect.get(base, 'item') === 'function';
            const reflectHasFn = Reflect.has(base, 'item') && Reflect.has(base, 'length') && Reflect.has(base, '0') && !Reflect.has(base, 'missing');
            const proxyCallOk = p.item(1) === 20 && p.tag === 4 && ('item' in p) && !('missing' in p);
            const substrOk = 'abcdef'.substr(2, 3) === 'cde' && 'abcdef'.substr(-2) === 'ef' && 'abcdef'.substr(1, -1) === '';
            const proto = Object.create(Array.prototype);
            const arr = [1, 2];
            Object.setPrototypeOf(arr, proto);
            const instOk = (arr instanceof Array) && Object.getPrototypeOf(arr) === proto;
            [reflectGetFn, reflectHasFn, proxyCallOk, substrOk, instOk].join(',');
            "#,
            false,
        )
        .expect("script ok");
    assert_eq!(rt.format_value(val), "true,true,true,true,true");
}

#[test]
fn html_dda_semantics() {
    let mut rt = Runtime::new(Box::new(BufferHostHooks::default()));
    let realm = rt.default_realm();
    let obj_id = rt.alloc_object(realm);
    assert!(rt.mark_html_dda(obj_id));
    rt.set_global_str(realm, "dda", JsValue::from_object(obj_id));
    let val = rt
        .eval_script(
            realm,
            "[typeof dda, !dda, dda == undefined, dda == null, dda === undefined, dda === null].join(',');",
            false,
        )
        .expect("dda script ok");
    assert_eq!(rt.format_value(val), "undefined,true,true,true,false,false");
}

struct CountingModuleHooks {
    loads: usize,
}

impl HostHooks for CountingModuleHooks {
    fn console_log(&mut self, _line: &str) {}
    fn now_millis(&self) -> f64 {
        0.0
    }
    fn resolve_module(&mut self, _referrer: &str, specifier: &str) -> Option<String> {
        Some(specifier.to_string())
    }
    fn load_module(
        &mut self,
        _referrer: &str,
        specifier: &str,
    ) -> Result<(String, String), String> {
        self.loads += 1;
        Ok((
            specifier.to_string(),
            format!("export const count = {};", self.loads),
        ))
    }
}

#[test]
fn eval_module_checks_cache_before_load_module() {
    let mut rt = Runtime::new(Box::new(CountingModuleHooks { loads: 0 }));
    let realm = rt.default_realm();
    let ns1 = rt
        .eval_module(realm, "", "https://example.test/cached.js", None, false)
        .expect("first load");
    let ns2 = rt
        .eval_module(realm, "", "https://example.test/cached.js", None, false)
        .expect("cached load");
    let c1 = rt.get_object_prop_str(realm, ns1, "count").unwrap();
    let c2 = rt.get_object_prop_str(realm, ns2, "count").unwrap();
    assert_eq!(rt.format_value(c1), "1");
    assert_eq!(rt.format_value(c2), "1");
}

#[test]
fn module_var_captured_by_closure_stays_module_local() {
    let mut rt = Runtime::new(Box::new(BufferHostHooks::default()));
    let realm = rt.default_realm();
    let ns = rt
        .eval_module(
            realm,
            "",
            "https://example.test/modvar.js",
            Some(
                r#"
                var items = ['a', 'b'];
                var prefix = 'ok';
                function render() { return prefix + ':' + items.join(','); }
                export const result = render();
                "#,
            ),
            false,
        )
        .expect("module eval ok");
    let res = rt.get_object_prop_str(realm, ns, "result").unwrap();
    assert_eq!(rt.format_value(res), "ok:a,b");
    assert!(rt.get_global_str(realm, "items").is_undefined());
}

#[test]
fn nested_try_catch_selects_innermost_handler_sync_and_async() {
    let mut rt = Runtime::new(Box::new(BufferHostHooks::default()));
    let realm = rt.default_realm();
    let sync_res = rt
        .eval_script(
            realm,
            r#"
            let log = [];
            try {
                try {
                    throw new Error('inner-sync');
                } catch (e) {
                    log.push('inner:' + e.message);
                }
                try {
                    try {
                        throw new Error('fin-prop');
                    } finally {
                        log.push('fin');
                    }
                } catch (e) {
                    log.push('caught:' + e.message);
                }
            } catch (e) {
                log.push('outer:' + e.message);
            }
            log.join('|');
            "#,
            false,
        )
        .expect("sync nested try/catch");
    assert_eq!(
        rt.format_value(sync_res),
        "inner:inner-sync|fin|caught:fin-prop"
    );

    rt.eval_script(
        realm,
        r#"
        var asyncOut = 'pending';
        (async function () {
            try {
                await Promise.resolve(1);
                let inner = 'none';
                try {
                    await Promise.reject(new Error('inner-async'));
                } catch (e) {
                    inner = e.message;
                }
                asyncOut = 'ok:' + inner;
            } catch (e) {
                asyncOut = 'outer:' + e.message;
            }
        })();
        "#,
        false,
    )
    .expect("async nested try/catch");
    rt.drain_microtasks(realm).expect("drain");
    let async_res = rt.get_global_str(realm, "asyncOut");
    assert_eq!(rt.format_value(async_res), "ok:inner-async");
}
