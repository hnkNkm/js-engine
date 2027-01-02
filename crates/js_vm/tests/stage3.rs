use std::collections::HashMap;
use std::time::Instant;

use js_vm::{HostHooks, JsValue, PropertyFlags, Runtime};

struct MemoryModuleHooks {
    logs: Vec<String>,
    modules: HashMap<String, String>,
}

impl MemoryModuleHooks {
    fn new(modules: Vec<(&str, &str)>) -> Self {
        let mut map = HashMap::new();
        for (k, v) in modules {
            map.insert(k.to_string(), v.to_string());
        }
        Self {
            logs: Vec::new(),
            modules: map,
        }
    }
}

impl HostHooks for MemoryModuleHooks {
    fn console_log(&mut self, line: &str) {
        self.logs.push(line.to_string());
    }

    fn now_millis(&self) -> f64 {
        0.0
    }

    fn load_module(
        &mut self,
        _referrer: &str,
        specifier: &str,
    ) -> Result<(String, String), String> {
        self.modules
            .get(specifier)
            .cloned()
            .map(|src| (specifier.to_string(), src))
            .ok_or_else(|| format!("module not found: {specifier}"))
    }
}

#[test]
fn pikevm_regexp_features_and_redos_resistance() {
    let mut rt = Runtime::new(Box::new(MemoryModuleHooks::new(vec![])));
    let realm = rt.default_realm();
    let src = r#"
        const re = /(\w+)-(\d+)/i;
        const m = re.exec("Item-42!");
        const g = /ab/g;
        const t1 = g.test("ab-ab");
        const li1 = g.lastIndex;
        const t2 = g.test("ab-ab");
        const li2 = g.lastIndex;
        const t3 = g.test("ab-ab");
        const slash = /[a/b]+/.exec("x/ba/y")[0];
        const alt = /(a+|ab)c/.exec("abc")[0];
        const alt3 = /foo|bar|baz/.exec("xxbazyy")[0];
        const matched = "a1 b22 c333".match(/\d+/g).join(",");
        const searched = "hello world".search(/wor/);
        const rep1 = "foo-bar-foo".replace(/foo/, "X");
        const rep2 = "foo-bar-foo".replace(/foo/g, "X");
        const repAll = "a.b.c".replaceAll(/\./g, "-");
        const parts = "one,two;three".split(/[,;]/).join("|");
        [m[0], m[1], m[2], t1, li1, t2, li2, t3, slash, alt, alt3, matched, searched, rep1, rep2, repAll, parts].join(" :: ");
    "#;
    let val = rt.eval_script(realm, src, false).expect("eval failed");
    assert_eq!(
        rt.format_value(val),
        "Item-42 :: Item :: 42 :: true :: 2 :: true :: 5 :: false :: /ba/ :: abc :: baz :: 1,22,333 :: 6 :: X-bar-foo :: X-bar-X :: a-b-c :: one|two|three"
    );

    // Classic catastrophic backtracking pattern must finish in milliseconds with PikeVM.
    let start = Instant::now();
    let redos_val = rt
        .eval_script(realm, r#"/(a+)+b/.test("a".repeat(30) + "c");"#, false)
        .expect("redos test failed");
    let elapsed = start.elapsed();
    assert_eq!(rt.format_value(redos_val), "false");
    assert!(
        elapsed.as_millis() < 500,
        "PikeVM took too long ({elapsed:?}), deduplication may be broken"
    );
}

#[test]
fn es_modules_isolation_caching_and_cycles() {
    let hooks = MemoryModuleHooks::new(vec![
        (
            "./counter.js",
            r#"
            let count = 0;
            export function inc() { count += 1; return count; }
            export const tag = "shared";
            "#,
        ),
        (
            "./a.js",
            r#"
            import { inc } from "./counter.js";
            export function fromA() { return inc(); }
            "#,
        ),
        (
            "./b.js",
            r#"
            import { inc } from "./counter.js";
            export function fromB() { return inc(); }
            "#,
        ),
        (
            "./math.js",
            r#"
            const secret = 100;
            export const base = 40;
            export function addBase(x) { return x + base + secret; }
            export default 2;
            "#,
        ),
        (
            "./cycle1.js",
            r#"
            import { getFromC1 } from "./cycle2.js";
            export function c1Val() { return 7; }
            export const result = getFromC1();
            "#,
        ),
        (
            "./cycle2.js",
            r#"
            import { c1Val } from "./cycle1.js";
            export function getFromC1() { return c1Val() * 6; }
            "#,
        ),
        (
            "./entry.js",
            r#"
            import def, { base as b, addBase } from "./math.js";
            import * as ns from "./math.js";
            import { fromA } from "./a.js";
            import { fromB } from "./b.js";
            import { result as cycleResult } from "./cycle1.js";
            const secret = 999;
            console.log(def + b, addBase(1), ns.base, typeof globalThis.secret, secret);
            console.log(fromA(), fromB(), cycleResult);
            "#,
        ),
    ]);

    let mut rt = Runtime::new(Box::new(hooks));
    let realm = rt.default_realm();
    let src = r#"
        import def, { base as b, addBase } from "./math.js";
        import * as ns from "./math.js";
        import { fromA } from "./a.js";
        import { fromB } from "./b.js";
        import { result as cycleResult } from "./cycle1.js";
        const secret = 999;
        console.log(def + b, addBase(1), ns.base, typeof globalThis.secret, secret);
        console.log(fromA(), fromB(), cycleResult);
    "#;
    rt.eval_module(realm, "", "./entry.js", Some(src), false)
        .expect("module eval failed");
    rt.drain_microtasks(realm).expect("microtasks failed");

    // Extract logs via eval/global check by re-checking module exports directly.
    let math_ns = rt
        .eval_module(realm, "", "./math.js", None, false)
        .expect("cached math");
    let secret_atom = rt.atoms.intern("secret");
    assert!(rt.heap.get_property(math_ns, secret_atom).is_undefined());
    assert!(rt.get_global(realm, secret_atom).is_undefined());

    let cycle_ns = rt
        .eval_module(realm, "", "./cycle1.js", None, false)
        .expect("cached cycle1");
    let res_atom = rt.atoms.intern("result");
    assert_eq!(
        rt.heap.get_property(cycle_ns, res_atom).as_int32(),
        Some(42)
    );
}

#[test]
fn map_and_set_same_value_zero_and_iteration() {
    let mut rt = Runtime::new(Box::new(MemoryModuleHooks::new(vec![])));
    let realm = rt.default_realm();
    let src = r#"
        const k1 = { id: 1 };
        const m = new Map();
        m.set(NaN, "nan-val");
        m.set(k1, "obj-val");
        m.set("a", 10);
        const delOk = m.delete("a");
        const pairs = [];
        for (const [k, v] of m) {
            pairs.push(String(v));
        }

        const s = new Set([1, 2, 2, NaN, NaN]);
        s.add(k1);
        const vals = [];
        for (const v of s) {
            vals.push(String(v));
        }
        [m.get(NaN), m.get(k1), m.has("a"), delOk, m.size, pairs.join(","), s.has(NaN), s.has(k1), s.size, vals.join(",")].join(" | ");
    "#;
    let val = rt.eval_script(realm, src, false).expect("eval failed");
    assert_eq!(
        rt.format_value(val),
        "nan-val | obj-val | false | true | 2 | nan-val,obj-val | true | true | 4 | 1,2,NaN,[object Object]"
    );
}

#[test]
fn array_buffer_and_typed_array_views() {
    let mut rt = Runtime::new(Box::new(MemoryModuleHooks::new(vec![])));
    let realm = rt.default_realm();
    let src = r#"
        const buf = new ArrayBuffer(8);
        const i32 = new Int32Array(buf);
        const u8 = new Uint8Array(buf);
        i32[0] = 0x04030201;
        const sub = u8.subarray(0, 4);
        const copied = buf.slice(0, 4);
        const u8Copy = new Uint8Array(copied);
        const iterated = [];
        for (const b of sub) {
            iterated.push(b);
        }
        const f64 = new Float64Array([1.5, 2.25]);
        [u8[0], u8[1], u8[2], u8[3], sub.length, iterated.join(","), u8Copy[3], f64[0] + f64[1]].join("|");
    "#;
    let val = rt.eval_script(realm, src, false).expect("eval failed");
    assert_eq!(rt.format_value(val), "1|2|3|4|4|1,2,3,4|4|3.75");
}

#[test]
fn incremental_gc_write_barriers_and_sweep() {
    let mut rt = Runtime::new(Box::new(MemoryModuleHooks::new(vec![])));
    let realm = rt.default_realm();
    rt.set_stress_gc(false);

    rt.eval_script(
        realm,
        r#"
        globalThis.holder = { keep: "init" };
        globalThis.arr = [];
        globalThis.map = new Map();
        for (let i = 0; i < 60; i++) {
            const dead = { payload: "garbage-" + i, nested: [i, i + 1, i + 2] };
        }
        "#,
        false,
    )
    .expect("setup failed");

    let before_live = rt.heap.total_live_allocations();

    // Start incremental marking cycle and advance partway so containers become Black.
    assert!(!rt.gc_step(5));
    assert!(rt.heap.incremental_active);

    // Allocate new white objects and attach them to existing (possibly Black) containers.
    rt.eval_script(
        realm,
        r#"
        globalThis.holder.keep = { survive: 123 };
        globalThis.arr.push({ survive: 456 });
        globalThis.map.set({ k: 1 }, { survive: 789 });
        "#,
        false,
    )
    .expect("mutation failed");

    // Step incremental GC to completion.
    let mut completed = false;
    for _ in 0..10_000 {
        if rt.gc_step(3) {
            completed = true;
            break;
        }
    }
    assert!(completed, "incremental GC did not finish");
    assert!(!rt.heap.incremental_active);

    let after_live = rt.heap.total_live_allocations();
    assert!(
        after_live < before_live,
        "expected dead allocations to be swept (before={before_live}, after={after_live})"
    );

    // Verify all newly linked objects survived the incremental cycle intact.
    let check = rt
        .eval_script(
            realm,
            r#"
            let mapSum = 0;
            for (const [k, v] of globalThis.map) {
                mapSum += k.k + v.survive;
            }
            globalThis.holder.keep.survive + globalThis.arr[0].survive + mapSum;
            "#,
            false,
        )
        .expect("check failed");
    assert_eq!(rt.format_value(check), "1369");
}

fn step_until_black(rt: &mut Runtime, mut is_black: impl FnMut(&Runtime) -> bool) {
    for _ in 0..100_000 {
        if is_black(rt) {
            return;
        }
        assert!(
            !rt.gc_step(1),
            "incremental GC completed before target became black"
        );
    }
    panic!("target did not become black during incremental marking");
}

fn finish_incremental_gc(rt: &mut Runtime) {
    let mut completed = false;
    for _ in 0..100_000 {
        if rt.gc_step(7) {
            completed = true;
            break;
        }
    }
    assert!(completed, "incremental GC did not finish");
    assert!(!rt.heap.incremental_active);
}

#[test]
fn incremental_gc_define_property_value_barrier() {
    let mut rt = Runtime::new(Box::new(MemoryModuleHooks::new(vec![])));
    let realm = rt.default_realm();
    rt.set_stress_gc(false);
    rt.heap.gc_threshold = usize::MAX;

    rt.eval_script(realm, "globalThis.holder = { keep: 'init' };", false)
        .expect("setup failed");

    let holder_id = rt
        .eval_script(realm, "globalThis.holder", false)
        .expect("holder lookup failed")
        .as_object()
        .expect("holder must be an object");
    step_until_black(&mut rt, |rt| {
        rt.heap.objects.color(holder_id.0) == js_vm::arena::MarkColor::Black
    });
    assert!(rt.heap.incremental_active);

    let keep_atom = rt.atoms.intern("keep");
    let survive_atom = rt.atoms.intern("survive");
    let new_id = rt.heap.alloc_object(None);
    rt.heap.set_own_property_with_flags(
        new_id,
        survive_atom.into(),
        JsValue::from_int32(123),
        PropertyFlags::DEFAULT_DATA,
    );
    rt.heap.set_own_property_with_flags(
        holder_id,
        keep_atom.into(),
        JsValue::from_object(new_id),
        PropertyFlags::DEFAULT_DATA,
    );
    assert!(
        rt.heap.incremental_active,
        "property definition unexpectedly completed incremental GC"
    );

    finish_incremental_gc(&mut rt);

    assert!(
        rt.heap.objects.is_live(new_id.0),
        "value defined via set_own_property_with_flags was swept"
    );
    assert_eq!(
        rt.heap.get_property(holder_id, keep_atom).as_object(),
        Some(new_id)
    );
    let check = rt
        .eval_script(realm, "globalThis.holder.keep.survive", false)
        .expect("check failed");
    assert_eq!(rt.format_value(check), "123");
}

#[test]
fn incremental_gc_accessor_update_barrier() {
    let mut rt = Runtime::new(Box::new(MemoryModuleHooks::new(vec![])));
    let realm = rt.default_realm();
    rt.set_stress_gc(false);
    rt.heap.gc_threshold = usize::MAX;

    rt.eval_script(realm, "globalThis.acc = {};", false)
        .expect("setup failed");

    let acc_id = rt
        .eval_script(realm, "globalThis.acc", false)
        .expect("acc lookup failed")
        .as_object()
        .expect("acc must be an object");
    let x_atom = rt.atoms.intern("x");
    rt.heap.define_accessor(acc_id, x_atom.into(), None, None);

    let shape = rt.heap.objects.get(acc_id.0).shape;
    let entry = rt
        .heap
        .shapes
        .lookup_entry(shape, x_atom.into())
        .expect("missing x property");
    let slots_id = rt.heap.objects.get(acc_id.0).slots;
    let stored = rt.heap.prop_slots.get(slots_id.0).values[entry.offset as usize];
    let accessor_id = stored.as_accessor().expect("x must be an accessor");
    step_until_black(&mut rt, |rt| {
        rt.heap.objects.color(acc_id.0) == js_vm::arena::MarkColor::Black
            && rt.heap.accessors.color(accessor_id.0) == js_vm::arena::MarkColor::Black
    });
    assert!(rt.heap.incremental_active);

    let getter_val = rt
        .eval_script(realm, "(function () { return 'new'; })", false)
        .expect("getter allocation failed");
    let getter_id = getter_val.as_function().expect("getter must be a function");
    rt.heap
        .define_accessor(acc_id, x_atom.into(), Some(getter_val), None);
    assert!(
        rt.heap.incremental_active,
        "accessor update unexpectedly completed incremental GC"
    );

    finish_incremental_gc(&mut rt);

    assert!(
        rt.heap.functions.is_live(getter_id.0),
        "updated accessor getter was swept"
    );
    let check = rt
        .eval_script(realm, "globalThis.acc.x", false)
        .expect("check failed");
    assert_eq!(rt.format_value(check), "new");
}

#[test]
fn incremental_gc_array_backing_object_barrier() {
    let mut rt = Runtime::new(Box::new(MemoryModuleHooks::new(vec![])));
    let realm = rt.default_realm();
    rt.set_stress_gc(false);
    rt.heap.gc_threshold = usize::MAX;

    rt.eval_script(realm, "globalThis.arr = [];", false)
        .expect("setup failed");
    let arr_id = rt
        .eval_script(realm, "globalThis.arr", false)
        .expect("arr lookup failed")
        .as_array()
        .expect("arr must be an array");
    step_until_black(&mut rt, |rt| {
        rt.heap.arrays.color(arr_id.0) == js_vm::arena::MarkColor::Black
    });
    assert!(rt.heap.incremental_active);

    rt.eval_script(realm, "globalThis.arr.extra = { survive: 11 };", false)
        .expect("mutation failed");
    let backing_id = rt
        .heap
        .arrays
        .get(arr_id.0)
        .props
        .expect("array backing object missing");
    assert!(rt.heap.incremental_active);

    finish_incremental_gc(&mut rt);

    assert!(
        rt.heap.objects.is_live(backing_id.0),
        "array backing object was swept"
    );
    let check = rt
        .eval_script(realm, "globalThis.arr.extra.survive", false)
        .expect("check failed");
    assert_eq!(rt.format_value(check), "11");
}

#[test]
fn incremental_gc_function_backing_object_barrier() {
    let mut rt = Runtime::new(Box::new(MemoryModuleHooks::new(vec![])));
    let realm = rt.default_realm();
    rt.set_stress_gc(false);
    rt.heap.gc_threshold = usize::MAX;

    rt.eval_script(realm, "globalThis.fn = function () {};", false)
        .expect("setup failed");
    let fn_id = rt
        .eval_script(realm, "globalThis.fn", false)
        .expect("fn lookup failed")
        .as_function()
        .expect("fn must be a function");
    step_until_black(&mut rt, |rt| {
        rt.heap.functions.color(fn_id.0) == js_vm::arena::MarkColor::Black
    });
    assert!(rt.heap.incremental_active);

    rt.eval_script(realm, "globalThis.fn.extra = { survive: 22 };", false)
        .expect("mutation failed");
    let backing_id = rt
        .heap
        .functions
        .get(fn_id.0)
        .backing_object
        .expect("function backing object missing");
    assert!(rt.heap.incremental_active);

    finish_incremental_gc(&mut rt);

    assert!(
        rt.heap.objects.is_live(backing_id.0),
        "function backing object was swept"
    );
    let check = rt
        .eval_script(realm, "globalThis.fn.extra.survive", false)
        .expect("check failed");
    assert_eq!(rt.format_value(check), "22");
}

#[test]
fn incremental_gc_function_prototype_assignment_barrier() {
    let mut rt = Runtime::new(Box::new(MemoryModuleHooks::new(vec![])));
    let realm = rt.default_realm();
    rt.set_stress_gc(false);
    rt.heap.gc_threshold = usize::MAX;

    rt.eval_script(realm, "globalThis.fn = function () {};", false)
        .expect("setup failed");
    let fn_id = rt
        .eval_script(realm, "globalThis.fn", false)
        .expect("fn lookup failed")
        .as_function()
        .expect("fn must be a function");
    step_until_black(&mut rt, |rt| {
        rt.heap.functions.color(fn_id.0) == js_vm::arena::MarkColor::Black
    });
    assert!(rt.heap.incremental_active);

    let proto_val = rt
        .eval_script(
            realm,
            "globalThis.fn.prototype = { marker: 33 }; globalThis.fn.prototype",
            false,
        )
        .expect("prototype assignment failed");
    let proto_id = proto_val.as_object().expect("prototype must be an object");
    assert!(rt.heap.incremental_active);

    finish_incremental_gc(&mut rt);

    assert!(
        rt.heap.objects.is_live(proto_id.0),
        "assigned function prototype was swept"
    );
    let check = rt
        .eval_script(realm, "globalThis.fn.prototype.marker", false)
        .expect("check failed");
    assert_eq!(rt.format_value(check), "33");
}

#[test]
fn incremental_gc_set_prototype_barrier() {
    let mut rt = Runtime::new(Box::new(MemoryModuleHooks::new(vec![])));
    let realm = rt.default_realm();
    rt.set_stress_gc(false);
    rt.heap.gc_threshold = usize::MAX;

    rt.eval_script(realm, "globalThis.objA = {}; globalThis.objB = {};", false)
        .expect("setup failed");
    let obj_a = rt
        .eval_script(realm, "globalThis.objA", false)
        .expect("objA lookup failed")
        .as_object()
        .expect("objA must be an object");
    let obj_b = rt
        .eval_script(realm, "globalThis.objB", false)
        .expect("objB lookup failed")
        .as_object()
        .expect("objB must be an object");
    step_until_black(&mut rt, |rt| {
        rt.heap.objects.color(obj_a.0) == js_vm::arena::MarkColor::Black
            && rt.heap.objects.color(obj_b.0) == js_vm::arena::MarkColor::Black
    });
    assert!(rt.heap.incremental_active);

    let protos = rt
        .eval_script(
            realm,
            r#"
            (function () {
                const pa = { protoMarker: 44 };
                const pb = { reflectMarker: 55 };
                Object.setPrototypeOf(globalThis.objA, pa);
                Reflect.setPrototypeOf(globalThis.objB, pb);
                return [pa, pb];
            })();
            "#,
            false,
        )
        .expect("prototype mutation failed");
    let protos_id = protos.as_array().expect("expected array result");
    let proto_a = rt.heap.arrays.get(protos_id.0).elements[0]
        .as_object()
        .expect("protoA must be an object");
    let proto_b = rt.heap.arrays.get(protos_id.0).elements[1]
        .as_object()
        .expect("protoB must be an object");
    assert!(rt.heap.incremental_active);

    finish_incremental_gc(&mut rt);

    assert!(
        rt.heap.objects.is_live(proto_a.0),
        "Object.setPrototypeOf prototype was swept"
    );
    assert!(
        rt.heap.objects.is_live(proto_b.0),
        "Reflect.setPrototypeOf prototype was swept"
    );
    let check_a = rt
        .eval_script(realm, "globalThis.objA.protoMarker", false)
        .expect("objA check failed");
    let check_b = rt
        .eval_script(realm, "globalThis.objB.reflectMarker", false)
        .expect("objB check failed");
    assert_eq!(rt.format_value(check_a), "44");
    assert_eq!(rt.format_value(check_b), "55");
}
