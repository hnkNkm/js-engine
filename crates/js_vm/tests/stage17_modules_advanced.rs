use std::collections::HashMap;

use js_vm::{BufferHostHooks, HostHooks, JsValue, Runtime, VmError};

struct ModuleHooks {
    modules: HashMap<String, String>,
    loads: usize,
}

impl ModuleHooks {
    fn new(modules: &[(&str, &str)]) -> Self {
        let mut map = HashMap::new();
        for (spec, source) in modules {
            map.insert(spec.to_string(), source.to_string());
        }
        Self {
            modules: map,
            loads: 0,
        }
    }
}

impl HostHooks for ModuleHooks {
    fn console_log(&mut self, _line: &str) {}

    fn now_millis(&self) -> f64 {
        0.0
    }

    fn load_module(
        &mut self,
        _referrer: &str,
        specifier: &str,
    ) -> Result<(String, String), String> {
        self.loads += 1;
        self.modules
            .get(specifier)
            .cloned()
            .map(|source| (specifier.to_string(), source))
            .ok_or_else(|| format!("module not found: {specifier}"))
    }
}

fn eval_out(rt: &mut Runtime, ns: js_vm::ObjectId, key: &str) -> String {
    let realm = rt.default_realm();
    let val = rt
        .get_object_prop_str(realm, ns, key)
        .unwrap_or_else(|e| panic!("failed to read {key}: {}", rt.format_error(&e)));
    rt.format_value(val)
}

#[test]
fn live_bindings_update_named_default_and_namespace() {
    let hooks = ModuleHooks::new(&[
        (
            "./counter.js",
            r#"
            export let count = 0;
            export const step = 2;
            export function inc() { count += step; return count; }
            "#,
        ),
        (
            "./counter_default.js",
            r#"
            let value = 10;
            export { value as default, value as alias };
            export function bump() { value += 3; return value; }
            "#,
        ),
    ]);
    let mut rt = Runtime::new(Box::new(hooks));
    let realm = rt.default_realm();
    let entry = r#"
        import { count, step, inc } from "./counter.js";
        import * as ns from "./counter.js";
        import valueDefault, { alias, bump } from "./counter_default.js";
        import * as defNs from "./counter_default.js";
        const before = [count, ns.count, valueDefault, alias, defNs.alias, defNs.default].join(",");
        const r1 = inc();
        const r2 = bump();
        const after = [count, ns.count, r1, valueDefault, alias, defNs.alias, defNs.default, r2].join(",");
        export const out = before + "|" + after;
        export { inc, bump, count as liveCount, ns as counterNs, valueDefault as liveDefault };
    "#;
    let ns = rt
        .eval_module(realm, "", "./entry.js", Some(entry), false)
        .expect("entry module");
    rt.drain_microtasks(realm).expect("drain");
    assert_eq!(
        eval_out(&mut rt, ns, "out"),
        "0,0,10,10,10,10|2,2,2,13,13,13,13,13"
    );
    assert_eq!(eval_out(&mut rt, ns, "liveCount"), "2");
    assert_eq!(eval_out(&mut rt, ns, "liveDefault"), "13");

    // Calling exported functions after evaluation keeps live views updated.
    let inc = rt.get_object_prop_str(realm, ns, "inc").unwrap();
    let bump = rt.get_object_prop_str(realm, ns, "bump").unwrap();
    assert_eq!(rt.format_value(inc), "[Function]");
    let _ = rt
        .call_value(realm, inc, JsValue::UNDEFINED, &[])
        .expect("inc call");
    let _ = rt
        .call_value(realm, bump, JsValue::UNDEFINED, &[])
        .expect("bump call");
    assert_eq!(eval_out(&mut rt, ns, "liveCount"), "4");
    assert_eq!(eval_out(&mut rt, ns, "liveDefault"), "16");
    let counter_ns = rt.get_object_prop_str(realm, ns, "counterNs").unwrap();
    let counter_obj = counter_ns.as_object().expect("namespace object");
    let count_val = rt.get_object_prop_str(realm, counter_obj, "count").unwrap();
    assert_eq!(rt.format_value(count_val), "4");
    let counter_default_ns = rt
        .eval_module(realm, "", "./counter_default.js", None, false)
        .expect("cached counter default");
    let default_val = rt
        .get_object_prop_str(realm, counter_default_ns, "default")
        .unwrap();
    assert_eq!(rt.format_value(default_val), "16");
    let alias_val = rt
        .get_object_prop_str(realm, counter_default_ns, "alias")
        .unwrap();
    assert_eq!(rt.format_value(alias_val), "16");
}

#[test]
fn reexports_export_star_and_ambiguity() {
    let hooks = ModuleHooks::new(&[
        (
            "./base.js",
            r#"
            export let a = 1;
            export let b = 2;
            export const c = 3;
            export default 4;
            export function bump() { a += 10; return a; }
            "#,
        ),
        (
            "./reexport.js",
            r#"
            export { a as renamedA, b, default as def } from "./base.js";
            export const own = 100;
            "#,
        ),
        (
            "./star.js",
            r#"
            export * from "./base.js";
            export const own = 200;
            "#,
        ),
        (
            "./star_shadow.js",
            r#"
            export * from "./base.js";
            export const a = 999;
            "#,
        ),
        (
            "./namespace_reexport.js",
            r#"export * as baseNs from "./base.js";"#,
        ),
        (
            "./amb1.js",
            r#"export const dup = 1; export const only1 = 11;"#,
        ),
        (
            "./amb2.js",
            r#"export const dup = 2; export const only2 = 22;"#,
        ),
        (
            "./amb.js",
            r#"export * from "./amb1.js"; export * from "./amb2.js";"#,
        ),
        (
            "./chain.js",
            r#"
            import { a } from "./base.js";
            export { a as chained };
            "#,
        ),
    ]);
    let mut rt = Runtime::new(Box::new(hooks));
    let realm = rt.default_realm();
    let entry = r#"
        import * as re from "./reexport.js";
        import * as star from "./star.js";
        import * as shadow from "./star_shadow.js";
        import * as nsre from "./namespace_reexport.js";
        import * as amb from "./amb.js";
        import * as chain from "./chain.js";
        import { bump } from "./base.js";
        const keys = Object.keys(star).sort().join(",");
        const keysAmb = Object.keys(amb).sort().join(",");
        const before = [re.renamedA, re.b, re.def, star.a, star.b, shadow.a, nsre.baseNs.a, chain.chained, "dup" in amb, amb.only1, amb.only2].join(",");
        bump();
        const after = [re.renamedA, re.b, star.a, star.b, shadow.a, nsre.baseNs.a, chain.chained, "default" in star, "own" in star].join(",");
        export const out = [keys, keysAmb, before, after].join("|");
    "#;
    let ns = rt
        .eval_module(realm, "", "./entry.js", Some(entry), false)
        .expect("entry module");
    rt.drain_microtasks(realm).expect("drain");
    assert_eq!(
        eval_out(&mut rt, ns, "out"),
        "a,b,bump,c,own|only1,only2|1,2,4,1,2,999,1,1,false,11,22|11,2,11,2,999,11,11,false,true"
    );
}

#[test]
fn namespace_is_immutable_with_string_tag_and_sorted_keys() {
    let hooks = ModuleHooks::new(&[(
        "./ns.js",
        r#"export let x = 1; export const y = "two"; export default 3;"#,
    )]);
    let mut rt = Runtime::new(Box::new(hooks));
    let realm = rt.default_realm();
    let entry = r#"
        import * as ns from "./ns.js";
        const keys = Object.keys(ns).join(",");
        const tag = Object.prototype.toString.call(ns);
        const ext = Object.isExtensible(ns);
        const proto = Object.getPrototypeOf(ns) === null;
        let setThrew = false;
        try { ns.x = 5; } catch (e) { setThrew = e instanceof TypeError; }
        let delThrew = false;
        try { delete ns.x; } catch (e) { delThrew = e instanceof TypeError; }
        export const result = [keys, tag, ext, proto, setThrew, delThrew, Symbol.toStringTag in ns, ns.x].join(",");
        export { ns };
    "#;
    let ns = rt
        .eval_module(realm, "", "./entry.js", Some(entry), false)
        .expect("entry module");
    rt.drain_microtasks(realm).expect("drain");
    assert_eq!(
        eval_out(&mut rt, ns, "result"),
        "default,x,y,[object Module],false,true,true,true,true,1"
    );

    let module_ns = rt
        .get_object_prop_str(realm, ns, "ns")
        .unwrap()
        .as_object()
        .expect("namespace object");
    rt.set_global_str(realm, "ns", JsValue::from_object(module_ns));
    let sloppy = rt
        .eval_script(
            realm,
            r#"
            let threw = false;
            try { ns.x = 42; } catch (e) { threw = true; }
            let delThrew = false;
            try { delete ns.x; } catch (e) { delThrew = true; }
            [threw, delThrew, ns.x, Object.keys(ns).join(",")].join(",");
            "#,
            false,
        )
        .expect("sloppy script");
    assert_eq!(rt.format_value(sloppy), "false,false,1,default,x,y");
}

#[test]
fn circular_live_bindings_and_tdz() {
    let hooks = ModuleHooks::new(&[
        (
            "./cycle_a.js",
            r#"
            import { b, setB } from "./cycle_b.js";
            export let a = 1;
            export function readB() { return b; }
            export function setA(v) { a = v; }
            export function bumpB() { setB(b + 1); }
            export function callSetA(v) { setA(v); }
            "#,
        ),
        (
            "./cycle_b.js",
            r#"
            import { a, readB, callSetA } from "./cycle_a.js";
            export let b = 2;
            export function readA() { return a; }
            export function setB(v) { b = v; }
            export function callReadB() { return readB(); }
            export function mutateA(v) { callSetA(v); }
            "#,
        ),
        (
            "./tdz_a.js",
            r#"
            import { y } from "./tdz_b.js";
            export const x = y;
            "#,
        ),
        (
            "./tdz_b.js",
            r#"
            import { x } from "./tdz_a.js";
            export const y = x;
            "#,
        ),
    ]);
    let mut rt = Runtime::new(Box::new(hooks));
    let realm = rt.default_realm();
    let entry = r#"
        import { readB, setA, bumpB } from "./cycle_a.js";
        import { readA, callReadB, mutateA } from "./cycle_b.js";
        const before = [readA(), readB(), callReadB()].join(",");
        mutateA(10);
        const afterA = [readA(), readB()].join(",");
        bumpB();
        const afterB = [readB(), readA(), callReadB()].join(",");
        export const out = [before, afterA, afterB].join("|");
    "#;
    let ns = rt
        .eval_module(realm, "", "./entry.js", Some(entry), false)
        .expect("entry module");
    rt.drain_microtasks(realm).expect("drain");
    assert_eq!(eval_out(&mut rt, ns, "out"), "1,2,2|10,2|3,10,3");

    let err = rt
        .eval_module(
            realm,
            "",
            "./cycle_entry.js",
            Some(r#"import "./tdz_a.js"; export const ok = true;"#),
            false,
        )
        .expect_err("TDZ cycle must fail");
    assert!(
        rt.format_error(&err).contains("ReferenceError"),
        "expected ReferenceError, got {}",
        rt.format_error(&err)
    );
}

#[test]
fn top_level_await_entry_and_static_importers() {
    let hooks = ModuleHooks::new(&[
        (
            "./dep.js",
            r#"
            export const value = await Promise.resolve(7);
            export let doubled = value * 2;
            "#,
        ),
        (
            "./entry.js",
            r#"
            import { value, doubled } from "./dep.js";
            export const sum = value + doubled;
            export const awaited = await Promise.resolve(1);
            export let after = sum + awaited;
            "#,
        ),
    ]);
    let mut rt = Runtime::new(Box::new(hooks));
    let realm = rt.default_realm();
    let ns = rt
        .eval_module(realm, "", "./entry.js", None, false)
        .expect("entry module");
    assert!(
        !rt.heap.is_extensible(ns),
        "namespace must be non-extensible while TLA is suspended"
    );
    // TLA has suspended; reading an uninitialized export throws TDZ ReferenceError.
    let before = rt.get_object_prop_str(realm, ns, "sum");
    assert!(
        matches!(before, Err(VmError::ReferenceError(_))),
        "expected TDZ ReferenceError before drain, got {before:?}"
    );
    rt.drain_microtasks(realm).expect("drain");
    assert_eq!(eval_out(&mut rt, ns, "sum"), "21");
    assert_eq!(eval_out(&mut rt, ns, "awaited"), "1");
    assert_eq!(eval_out(&mut rt, ns, "after"), "22");

    // Direct source override TLA entry module.
    let ns2 = rt
        .eval_module(
            realm,
            "",
            "./inline.js",
            Some("export const x = await Promise.resolve(42); export let y = x + 1;"),
            false,
        )
        .expect("inline TLA module");
    let before_x = rt.get_object_prop_str(realm, ns2, "x");
    assert!(
        matches!(before_x, Err(VmError::ReferenceError(_))),
        "expected TDZ ReferenceError before drain, got {before_x:?}"
    );
    rt.drain_microtasks(realm).expect("drain");
    assert_eq!(eval_out(&mut rt, ns2, "x"), "42");
    assert_eq!(eval_out(&mut rt, ns2, "y"), "43");
}

#[test]
fn top_level_await_rejection_and_dynamic_import() {
    let hooks = ModuleHooks::new(&[
        (
            "./bad.js",
            r#"
            export const before = 1;
            await Promise.reject(new Error("boom"));
            export const after = 2;
            "#,
        ),
        (
            "./tla_dep.js",
            r#"export const value = await Promise.resolve(5);"#,
        ),
        (
            "./dynamic_tla.js",
            r#"
            let got = 0;
            let caught = "";
            try {
                const ns = await import("./tla_dep.js");
                got = ns.value;
                await import("./bad.js");
            } catch (e) {
                caught = e.message;
            }
            export const out = got + ":" + caught;
            "#,
        ),
        (
            "./caught.js",
            r#"
            export let caught = "";
            try { await Promise.reject("boom"); } catch (e) { caught = String(e); }
            export const done = true;
            "#,
        ),
    ]);
    let mut rt = Runtime::new(Box::new(hooks));
    let realm = rt.default_realm();

    let bad_ns = rt
        .eval_module(realm, "", "./bad.js", None, false)
        .expect("bad module returns namespace while suspended");
    assert_eq!(eval_out(&mut rt, bad_ns, "before"), "1");
    rt.drain_microtasks(realm)
        .expect("drain rejects asynchronously");
    let after = rt.get_object_prop_str(realm, bad_ns, "after");
    assert!(
        matches!(after, Err(VmError::ReferenceError(_))),
        "after export must remain uninitialized, got {after:?}"
    );
    let cached = rt
        .eval_module(realm, "", "./bad.js", None, false)
        .expect_err("cached rejected module surfaces rejection");
    assert!(
        rt.format_error(&cached).contains("boom"),
        "unexpected error: {}",
        rt.format_error(&cached)
    );

    let caught_ns = rt
        .eval_module(realm, "", "./caught.js", None, false)
        .expect("caught module");
    rt.drain_microtasks(realm).expect("drain caught");
    assert_eq!(eval_out(&mut rt, caught_ns, "caught"), "boom");
    assert_eq!(eval_out(&mut rt, caught_ns, "done"), "true");

    let dynamic_ns = rt
        .eval_module(realm, "", "./dynamic_tla.js", None, false)
        .expect("dynamic TLA module");
    rt.drain_microtasks(realm).expect("drain dynamic");
    assert_eq!(eval_out(&mut rt, dynamic_ns, "out"), "5:boom");
}

#[test]
fn live_default_function_and_class_bindings() {
    let hooks = ModuleHooks::new(&[
        (
            "./default_func.js",
            r#"
            export default function fn() { return 1; }
            export function replace() { fn = () => 2; }
            "#,
        ),
        (
            "./default_class.js",
            r#"
            export default class C { value() { return 1; } }
            export function replaceClass() { C = class { value() { return 3; } }; }
            "#,
        ),
    ]);
    let mut rt = Runtime::new(Box::new(hooks));
    let realm = rt.default_realm();
    let entry = r#"
        import fn, { replace } from "./default_func.js";
        import * as fnNs from "./default_func.js";
        import C, { replaceClass } from "./default_class.js";
        import * as classNs from "./default_class.js";
        const before = fn() + ":" + fnNs.default() + ":" + new C().value() + ":" + new classNs.default().value();
        replace();
        replaceClass();
        const after = fn() + ":" + fnNs.default() + ":" + new C().value() + ":" + new classNs.default().value();
        export const out = before + "|" + after;
    "#;
    let ns = rt
        .eval_module(realm, "", "./entry.js", Some(entry), false)
        .expect("entry module");
    rt.drain_microtasks(realm).expect("drain");
    assert_eq!(eval_out(&mut rt, ns, "out"), "1:1:1:1|2:2:3:3");
}

#[test]
fn static_importer_waits_for_rejected_async_dependency() {
    let hooks = ModuleHooks::new(&[
        (
            "./bad_dep.js",
            r#"
            await Promise.reject(new Error("depfail"));
            export const nope = 1;
            "#,
        ),
        (
            "./importer.js",
            r#"
            import { nope } from "./bad_dep.js";
            export const value = nope;
            "#,
        ),
    ]);
    let mut rt = Runtime::new(Box::new(hooks));
    let realm = rt.default_realm();
    let ns = rt
        .eval_module(realm, "", "./importer.js", None, false)
        .expect("importer returns suspended namespace");
    let before = rt.get_object_prop_str(realm, ns, "value");
    assert!(
        matches!(before, Err(VmError::ReferenceError(_))),
        "importer export must stay TDZ while dependency is pending, got {before:?}"
    );
    rt.drain_microtasks(realm).expect("drain");
    let after = rt.get_object_prop_str(realm, ns, "value");
    assert!(
        matches!(after, Err(VmError::ReferenceError(_))),
        "importer export must stay TDZ after dependency rejection, got {after:?}"
    );
    let cached = rt
        .eval_module(realm, "", "./importer.js", None, false)
        .expect_err("cached importer surfaces dependency rejection");
    assert!(
        rt.format_error(&cached).contains("depfail"),
        "unexpected error: {}",
        rt.format_error(&cached)
    );
}

#[test]
fn dynamic_import_live_binding_and_source_override_cache_behavior() {
    let hooks = ModuleHooks::new(&[(
        "./counter.js",
        r#"
        export let count = 0;
        export function inc() { count += 1; return count; }
        "#,
    )]);
    let mut rt = Runtime::new(Box::new(hooks));
    let realm = rt.default_realm();
    let entry = r#"
        const ns = await import("./counter.js");
        const before = ns.count;
        ns.inc();
        const after = ns.count;
        export const out = before + "," + after;
        export { ns as counterNs };
    "#;
    let ns = rt
        .eval_module(realm, "", "./entry.js", Some(entry), false)
        .expect("entry module");
    rt.drain_microtasks(realm).expect("drain");
    assert_eq!(eval_out(&mut rt, ns, "out"), "0,1");
    let counter_ns = rt
        .get_object_prop_str(realm, ns, "counterNs")
        .unwrap()
        .as_object()
        .expect("namespace");
    let counter_count = rt.get_object_prop_str(realm, counter_ns, "count").unwrap();
    assert_eq!(rt.format_value(counter_count), "1");

    // Source overrides always recompile fresh sources for the same specifier.
    let ns1 = rt
        .eval_module(
            realm,
            "",
            "https://example.test/override.js",
            Some("export let v = 1; export function setV(n){ v = n; }"),
            false,
        )
        .expect("first override");
    assert_eq!(eval_out(&mut rt, ns1, "v"), "1");
    let setter = rt.get_object_prop_str(realm, ns1, "setV").unwrap();
    rt.call_value(realm, setter, JsValue::UNDEFINED, &[JsValue::from_int32(9)])
        .expect("setV");
    assert_eq!(eval_out(&mut rt, ns1, "v"), "9");
    let ns2 = rt
        .eval_module(
            realm,
            "",
            "https://example.test/override.js",
            Some("export let v = 2;"),
            false,
        )
        .expect("second override");
    assert_eq!(eval_out(&mut rt, ns2, "v"), "2");
    assert_eq!(eval_out(&mut rt, ns1, "v"), "9");
}

#[test]
fn module_strictness_and_early_errors() {
    let mut rt = Runtime::new(Box::new(BufferHostHooks::default()));
    let realm = rt.default_realm();

    for src in [
        "await 1;",
        "function f() { await 1; }",
        "import x from \"m\";",
        "export const x = 1;",
    ] {
        let err = rt
            .eval_script(realm, src, false)
            .expect_err(&format!("script must reject module-only syntax: {src}"));
        assert!(
            matches!(err, VmError::SyntaxError(_)),
            "expected SyntaxError for {src}, got {err:?}"
        );
    }
    for src in [
        "export const x = 1; export const x = 2;",
        "export default 1; export { x as default };",
        "export { missing };",
        "function f() { await 1; } export const x = 1;",
        "new.target; export const x = 1;",
        "return; export const x = 1;",
        "function f() { import x from \"m\"; } export const x = 1;",
        "import x from \"m\"; x = 2; export {};",
    ] {
        let err = rt
            .eval_module(realm, "", "https://example.test/bad.js", Some(src), false)
            .expect_err(&format!("module must reject: {src}"));
        assert!(
            matches!(err, VmError::SyntaxError(_)),
            "expected SyntaxError for {src}, got {err:?}"
        );
    }

    // Top-level await is valid in modules, including nested blocks/loops.
    let ns = rt
        .eval_module(
            realm,
            "",
            "https://example.test/await.js",
            Some(
                r#"
                let total = 0;
                for (const v of await Promise.resolve([1, 2, 3])) {
                    total += v;
                }
                if (await Promise.resolve(true)) {
                    total += await Promise.resolve(4);
                }
                export const result = total;
                "#,
            ),
            false,
        )
        .expect("module await forms");
    rt.drain_microtasks(realm).expect("drain");
    assert_eq!(eval_out(&mut rt, ns, "result"), "10");
}

#[test]
fn live_modules_and_tla_under_stress_gc() {
    let hooks = ModuleHooks::new(&[
        (
            "./counter.js",
            r#"
            export let count = 0;
            export function inc() { count += 1; return count; }
            export default function current() { return count; }
            "#,
        ),
        (
            "./tla.js",
            r#"
            export const base = await Promise.resolve(100);
            export let total = base;
            export function add(n) { total += n; return total; }
            "#,
        ),
    ]);
    let mut rt = Runtime::new(Box::new(hooks));
    rt.set_stress_gc(true);
    let realm = rt.default_realm();
    let entry = r#"
        import * as counter from "./counter.js";
        import current from "./counter.js";
        import * as tla from "./tla.js";
        export { counter, current, tla };
        export const start = tla.total;
    "#;
    let ns = rt
        .eval_module(realm, "", "./entry.js", Some(entry), false)
        .expect("entry");
    rt.drain_microtasks(realm).expect("drain");
    assert_eq!(eval_out(&mut rt, ns, "start"), "100");

    let counter = rt
        .get_object_prop_str(realm, ns, "counter")
        .unwrap()
        .as_object()
        .unwrap();
    let tla = rt
        .get_object_prop_str(realm, ns, "tla")
        .unwrap()
        .as_object()
        .unwrap();
    let inc = rt.get_object_prop_str(realm, counter, "inc").unwrap();
    let add = rt.get_object_prop_str(realm, tla, "add").unwrap();
    let current = rt.get_object_prop_str(realm, ns, "current").unwrap();
    for i in 0..16 {
        let _ = rt.call_value(realm, inc, JsValue::UNDEFINED, &[]).unwrap();
        let _ = rt
            .call_value(realm, add, JsValue::UNDEFINED, &[JsValue::from_int32(1)])
            .unwrap();
        rt.collect_garbage();
        if i % 4 == 0 {
            let c = rt.get_object_prop_str(realm, counter, "count").unwrap();
            assert_eq!(rt.format_value(c), (i + 1).to_string());
            let c2 = rt
                .call_value(realm, current, JsValue::UNDEFINED, &[])
                .unwrap();
            assert_eq!(rt.format_value(c2), (i + 1).to_string());
            let t = rt.get_object_prop_str(realm, tla, "total").unwrap();
            assert_eq!(rt.format_value(t), (100 + i + 1).to_string());
        }
    }
    rt.collect_garbage();
    let final_count = rt.get_object_prop_str(realm, counter, "count").unwrap();
    assert_eq!(rt.format_value(final_count), "16");
    let final_total = rt.get_object_prop_str(realm, tla, "total").unwrap();
    assert_eq!(rt.format_value(final_total), "116");
}
