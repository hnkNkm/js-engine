use std::collections::HashMap;

use js_vm::{HostHooks, Runtime};

struct ModuleHooks {
    modules: HashMap<String, String>,
}

impl ModuleHooks {
    fn new(modules: &[(&str, &str)]) -> Self {
        let mut map = HashMap::new();
        for (spec, source) in modules {
            map.insert(spec.to_string(), source.to_string());
        }
        Self { modules: map }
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
fn module_namespace_sorted_keys_descriptors_and_live_bindings() {
    let hooks = ModuleHooks::new(&[(
        "./ns.js",
        r#"
        const z = "Z";
        const a = "a";
        const hi = "astral1";
        const emoji = "astral2";
        const bmp = "private";
        export { z as "Z", a as "a", hi as "\u{10000}", emoji as "\u{1F600}", bmp as "\uE000" };
        export let count = 0;
        export function inc() { count += 1; return count; }
        "#,
    )]);
    let mut rt = Runtime::new(Box::new(hooks));
    let realm = rt.default_realm();
    let entry = r#"
        import * as ns from "./ns.js";
        import { inc } from "./ns.js";
        const out = [];
        const keysBefore = Object.keys(ns).join("|");
        const namesBefore = Object.getOwnPropertyNames(ns).join("|");
        const reflectBefore = Reflect.ownKeys(ns).map((k) => String(k)).join("|");
        const d = Object.getOwnPropertyDescriptor(ns, "count");
        out.push("keys=" + keysBefore);
        out.push("names=" + namesBefore);
        out.push("reflect=" + reflectBefore);
        out.push("desc=" + [d.value, d.writable, d.enumerable, d.configurable].join(":"));
        const all = Object.getOwnPropertyDescriptors(ns);
        const allNames = Object.getOwnPropertyNames(all).join("|");
        const allD = all.count;
        out.push("all=" + allNames + ":" + [allD.value, allD.writable, allD.enumerable, allD.configurable].join(":"));
        out.push("syms=" + Object.getOwnPropertySymbols(ns).length + ":" + (Object.getOwnPropertySymbols(ns)[0] === Symbol.toStringTag));
        out.push("tag=" + Object.prototype.toString.call(ns));
        out.push("frozen=" + [Object.isExtensible(ns), Object.isSealed(ns), Object.isFrozen(ns)].join(":"));

        const before = ns.count;
        inc();
        const after = ns.count;
        const d2 = Object.getOwnPropertyDescriptor(ns, "count");
        out.push("live=" + before + ":" + after + ":" + d2.value);

        const setStrict = (function () { "use strict"; try { ns.count = 99; return false; } catch (e) { return e instanceof TypeError; } })();
        const delStrict = (function () { "use strict"; try { delete ns.count; return false; } catch (e) { return e instanceof TypeError; } })();
        out.push("immutable=" + [setStrict, delStrict, Reflect.set(ns, "count", 5), Reflect.deleteProperty(ns, "count"), ns.count].join(":"));

        out.push("define=" + [
            Reflect.defineProperty(ns, "count", { value: ns.count }),
            Reflect.defineProperty(ns, "count", { value: ns.count + 1 }),
            Reflect.defineProperty(ns, "count", { writable: false }),
            Reflect.defineProperty(ns, "count", { enumerable: false }),
            Reflect.defineProperty(ns, "count", { configurable: true }),
            Reflect.defineProperty(ns, "count", { get() { return 1; } }),
        ].join(":"));

        let objDefineSame = true;
        let objDefineDiff = false;
        try { Object.defineProperty(ns, "count", { value: ns.count }); } catch (e) { objDefineSame = false; }
        try { Object.defineProperty(ns, "count", { value: ns.count + 1 }); } catch (e) { objDefineDiff = e instanceof TypeError; }
        let freezeThrew = false;
        try { Object.freeze(ns); } catch (e) { freezeThrew = e instanceof TypeError; }
        const sealed = Object.seal(ns);
        out.push("obj=" + [objDefineSame, objDefineDiff, freezeThrew, sealed === ns, Object.isSealed(ns), Object.isFrozen(ns)].join(":"));

        export const result = out.join("|");
        "#;
    let ns = rt
        .eval_module(realm, "", "./entry.js", Some(entry), false)
        .expect("entry module");
    rt.drain_microtasks(realm).expect("drain");
    assert_eq!(
        eval_out(&mut rt, ns, "result"),
        [
            "keys=Z|a|count|inc|\u{10000}|😀|\u{E000}",
            "names=Z|a|count|inc|\u{10000}|😀|\u{E000}",
            "reflect=Z|a|count|inc|\u{10000}|😀|\u{E000}|Symbol(Symbol.toStringTag)",
            "desc=0:true:true:false",
            "all=Z|a|count|inc|\u{10000}|😀|\u{E000}:0:true:true:false",
            "syms=1:true",
            "tag=[object Module]",
            "frozen=false:true:false",
            "live=0:1:1",
            "immutable=true:true:false:false:1",
            "define=true:false:false:false:false:false",
            "obj=true:true:true:true:true:false",
        ]
        .join("|")
    );
}

#[test]
fn module_namespace_reexports_are_sorted_and_live() {
    let hooks = ModuleHooks::new(&[
        (
            "./base.js",
            r#"
            export let v = 1;
            export const z = 9;
            export function bump() { v += 5; }
            "#,
        ),
        (
            "./re.js",
            r#"
            export { v as "\u{10000}", z as "\uE000", bump } from "./base.js";
            export const a = 2;
            "#,
        ),
    ]);
    let mut rt = Runtime::new(Box::new(hooks));
    let realm = rt.default_realm();
    let entry = r#"
        import * as re from "./re.js";
        import { bump } from "./re.js";
        const keys = Object.keys(re).join("|");
        const before = re["\u{10000}"];
        bump();
        const after = re["\u{10000}"];
        const desc = Object.getOwnPropertyDescriptor(re, "\u{10000}");
        export const out = [keys, before, after, desc.writable, desc.enumerable, desc.configurable].join("|");
        "#;
    let ns = rt
        .eval_module(realm, "", "./entry.js", Some(entry), false)
        .expect("entry module");
    rt.drain_microtasks(realm).expect("drain");
    assert_eq!(
        eval_out(&mut rt, ns, "out"),
        "a|bump|\u{10000}|\u{E000}|1|6|true|true|false"
    );
}

#[test]
fn cyclic_star_reexports_resolve_without_losing_exports() {
    let hooks = ModuleHooks::new(&[
        (
            "./a.js",
            r#"
            export * from "./b.js";
            export const a = "A";
            "#,
        ),
        (
            "./b.js",
            r#"
            export * from "./a.js";
            export const b = "B";
            "#,
        ),
        (
            "./x.js",
            r#"
            export * from "./y.js";
            "#,
        ),
        (
            "./y.js",
            r#"
            export * from "./z.js";
            "#,
        ),
        (
            "./z.js",
            r#"
            export * from "./x.js";
            export const z = "Z";
            "#,
        ),
    ]);
    let mut rt = Runtime::new(Box::new(hooks));
    let realm = rt.default_realm();
    let entry = r#"
        import * as a from "./a.js";
        import * as b from "./b.js";
        import * as x from "./x.js";
        import * as z from "./z.js";
        export const out = [
            Object.keys(a).join(","),
            a.a,
            a.b,
            Object.keys(b).join(","),
            b.a,
            b.b,
            Object.keys(x).join(","),
            x.z,
            z.z,
        ].join("|");
        "#;
    let ns = rt
        .eval_module(realm, "", "./entry.js", Some(entry), false)
        .expect("entry module");
    rt.drain_microtasks(realm).expect("drain");
    assert_eq!(eval_out(&mut rt, ns, "out"), "a,b|A|B|a,b|A|B|z|Z|Z");
}

#[test]
fn cyclic_specifier_reexport_errors_and_cyclic_ambiguity_is_omitted() {
    // A pure specifier cycle with no underlying binding must report a linking
    // error rather than recursing forever.
    let hooks = ModuleHooks::new(&[
        (
            "./a.js",
            r#"export { x } from "./b.js"; export const a = 1;"#,
        ),
        (
            "./b.js",
            r#"export { x } from "./a.js"; export const b = 2;"#,
        ),
    ]);
    let mut rt = Runtime::new(Box::new(hooks));
    let realm = rt.default_realm();
    let res = rt.eval_module(
        realm,
        "",
        "./entry.js",
        Some(r#"import * as a from "./a.js"; export const out = Object.keys(a).join(",");"#),
        false,
    );
    assert!(res.is_err(), "pure cyclic re-export should fail linking");

    // Two star paths in a cycle provide different bindings for `x`, so the
    // cyclic star must mark it ambiguous and omit it from both namespaces.
    let hooks = ModuleHooks::new(&[
        ("./a.js", r#"export * from "./b.js"; export const a = 1;"#),
        (
            "./b.js",
            r#"export * from "./a.js"; export * from "./c.js"; export * from "./d.js";"#,
        ),
        ("./c.js", r#"export const x = "c";"#),
        ("./d.js", r#"export const x = "d";"#),
    ]);
    let mut rt = Runtime::new(Box::new(hooks));
    let realm = rt.default_realm();
    let entry = r#"
        import * as a from "./a.js";
        import * as b from "./b.js";
        export const out = [
            Object.keys(a).join(","),
            Object.keys(b).join(","),
            "x" in a,
            "x" in b,
        ].join("|");
        "#;
    let ns = rt
        .eval_module(realm, "", "./entry.js", Some(entry), false)
        .expect("entry module");
    rt.drain_microtasks(realm).expect("drain");
    assert_eq!(eval_out(&mut rt, ns, "out"), "a|a|false|false");
}
