use std::collections::HashMap;

use js_vm::{BufferHostHooks, HostHooks, ObjectId, RealmId, Runtime, VmError};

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

fn make_rt(stress_gc: bool) -> Runtime {
    let mut rt = Runtime::new(Box::new(BufferHostHooks::default()));
    rt.set_stress_gc(stress_gc);
    rt
}

fn eval_string(rt: &mut Runtime, realm: RealmId, src: &str) -> String {
    let val = rt
        .eval_script(realm, src, false)
        .unwrap_or_else(|e| panic!("eval failed: {} for {src}", rt.format_error(&e)));
    rt.format_value(val)
}

fn assert_syntax_error(rt: &mut Runtime, realm: RealmId, src: &str) {
    let err = rt
        .eval_script(realm, src, false)
        .expect_err("expected SyntaxError");
    assert!(
        matches!(err, VmError::SyntaxError(_)),
        "expected SyntaxError for {src:?}, got {err:?}"
    );
}

fn eval_out(rt: &mut Runtime, ns: ObjectId, key: &str) -> String {
    let realm = rt.default_realm();
    let val = rt
        .get_object_prop_str(realm, ns, key)
        .unwrap_or_else(|e| panic!("failed to read {key}: {}", rt.format_error(&e)));
    rt.format_value(val)
}

#[test]
fn leading_dot_decimal_literals() {
    for stress_gc in [false, true] {
        let mut rt = make_rt(stress_gc);
        let realm = rt.default_realm();
        let out = eval_string(
            &mut rt,
            realm,
            r#"
            const values = [.5, .5624, .01, .5e2, .5E-2, 1., 1.e2];
            const x = .5;
            const obj = { a: 1 };
            const chosen = true ? .25 : 1;
            const value = obj?.a;
            [values.join(","), x, 1..toString(), (1.0).toString(), (.5).toString(), chosen, value].join("|");
            "#,
        );
        assert_eq!(out, "0.5,0.5624,0.01,50,0.005,1,100|0.5|1|1|0.5|0.25|1");

        // A dot followed by a digit after an expression is not member access.
        assert_syntax_error(&mut rt, realm, "const y = a.5;");
        assert_syntax_error(&mut rt, realm, "const y = a?.5;");
        assert_syntax_error(&mut rt, realm, "1.toString();");

        // ASI after a leading-dot literal still works.
        assert_eq!(
            eval_string(&mut rt, realm, "let a = .5\nlet b = .25\na + b"),
            "0.75"
        );
    }
}

#[test]
fn switch_case_lexical_declarations_do_not_panic() {
    let mut rt = make_rt(false);
    let realm = rt.default_realm();
    let out = eval_string(
        &mut rt,
        realm,
        r#"
        function f(x) {
            switch (x) {
                case 1:
                    let a = 1;
                    return a;
                default:
                    return -1;
            }
        }
        function g(x) {
            switch (x) {
                case 2:
                    const b = 2;
                    return b;
            }
        }
        function h(x) {
            switch (x) {
                case 1:
                    let a = 5;
                    {
                        let a = 6;
                        return a;
                    }
            }
        }
        [f(1), f(0), g(2), h(1)].join(",");
        "#,
    );
    assert_eq!(out, "1,-1,2,6");
}

#[test]
fn unicode_escaped_identifiers_and_property_names() {
    for stress_gc in [false, true] {
        let mut rt = make_rt(stress_gc);
        let realm = rt.default_realm();
        let out = eval_string(
            &mut rt,
            realm,
            r#"
            const o = { \u0275prov: 1 };
            const \u0061bc = 5;
            const \u{1D49C} = 7;
            let labelHit = 0;
            \u006cbl: while (true) {
                labelHit = 1;
                break \u006cbl;
            }
            class Box {
                #\u0078 = 42;
                get() { return this.#\u0078; }
            }
            const box = new Box();
            const target = {};
            target.\u0069f = 9;
            var \u0076al = 11;
            [o.\u0275prov, o["ɵprov"], abc, \u{1D49C}, labelHit, box.get(), target.if, ({ \u0275prov: 3 }).\u0275prov, \u0076al].join(",");
            "#,
        );
        assert_eq!(out, "1,1,5,7,1,42,9,3,11");

        for src in [
            r"var \u0069f = 1;",
            r"\u0069f (true) {}",
            r"const { \u0069f } = {};",
            r"const o = { \u0069f };",
            r"var \u0030x = 1;",
            r"var \uD800 = 1;",
            r"var \u{110000} = 1;",
            r"var a\u0020b = 1;",
        ] {
            assert_syntax_error(&mut rt, realm, src);
        }
    }
}

#[test]
fn lone_surrogate_string_literals() {
    for stress_gc in [false, true] {
        let mut rt = make_rt(stress_gc);
        let realm = rt.default_realm();
        let out = eval_string(
            &mut rt,
            realm,
            r#"
            const lone = "\ud801";
            const high = "\uD800";
            const low = "\u{DC00}";
            const pair = "\uD83D\uDE00";
            const cp = "\u{1F600}";
            const fromCode = String.fromCharCode(0xD801);
            const fromCP = String.fromCodePoint(0xD800);
            const fromAstral = String.fromCodePoint(0x1F600);
            const concat = lone + "a";
            const json = JSON.stringify(lone);
            const parsed = JSON.parse(json);
            const obj = { "\ud801": 7 };
            const tagged = (function(strings) {
                return [strings[0].length, strings[0].charCodeAt(0), strings.raw[0].length].join(":");
            })`\ud801`;
            const template = `\ud801${1}\ud802`;
            [
                lone.length,
                lone.charCodeAt(0),
                lone.charCodeAt(1),
                high.length,
                high.charCodeAt(0),
                low.length,
                low.charCodeAt(0),
                pair.length,
                pair === cp,
                pair.charCodeAt(0),
                pair.charCodeAt(1),
                pair.codePointAt(0),
                cp === fromAstral,
                fromAstral.length,
                fromCode.length,
                fromCode.charCodeAt(0),
                fromCode === lone,
                fromCP.length,
                fromCP.charCodeAt(0),
                JSON.stringify(pair) === JSON.stringify(cp),
                json.length,
                json === "\"\\ud801\"",
                parsed.length,
                parsed.charCodeAt(0),
                parsed === lone,
                concat.length,
                concat.charCodeAt(0),
                concat.charCodeAt(1),
                JSON.stringify(concat) === "\"\\ud801a\"",
                lone === "\ufffd",
                lone.charAt(0).charCodeAt(0),
                lone.slice(0, 1).charCodeAt(0),
                lone.substring(0, 1).charCodeAt(0),
                lone.at(0).charCodeAt(0),
                lone.concat("\ud802").length,
                lone.concat("\ud802").charCodeAt(1),
                obj["\ud801"],
                JSON.stringify(obj) === "{\"\\ud801\":7}",
                tagged,
                template.length,
                template.charCodeAt(0),
                template.charCodeAt(1),
                template.charCodeAt(2),
                String(lone) === lone,
                lone + pair === "\ud801\uD83D\uDE00"
            ].join(",");
            "#,
        );
        assert_eq!(
            out,
            "1,55297,NaN,1,55296,1,56320,2,true,55357,56832,128512,true,2,1,55297,true,1,55296,true,8,true,1,55297,true,2,55297,97,true,false,55297,55297,55297,55297,2,55298,7,true,1:55297:6,3,55297,49,55298,true,true"
        );

        for src in [r#""\u{110000}""#, r#""\u{}""#, r#""\x4""#, r#""\xzz""#] {
            assert_syntax_error(&mut rt, realm, src);
        }
    }
}

#[test]
fn module_export_reserved_and_string_aliases() {
    let hooks = ModuleHooks::new(&[
        (
            "./base.js",
            r#"
            export let value = 1;
            export default 42;
            export { value as "foo-bar" };
            export const z = 9;
            export { z as "a-b" };
            export function bump() { value += 1; return value; }
            "#,
        ),
        (
            "./reexport.js",
            r#"
            export { default as foo, "foo-bar" as fb, "a-b" as ab } from "./base.js";
            export { value as "re-exported" } from "./base.js";
            export * as "ns-x" from "./base.js";
            export { z as \u0064efault } from "./base.js";
            "#,
        ),
    ]);
    let mut rt = Runtime::new(Box::new(hooks));
    let realm = rt.default_realm();
    let entry = r#"
        import * as re from "./reexport.js";
        import { "foo-bar" as direct } from "./base.js";
        const ns = await import("./base.js");
        const before = [
            re.foo,
            re.fb,
            re.ab,
            re["re-exported"],
            re.default,
            re["ns-x"].value,
            re["ns-x"].default,
            direct,
            ns["foo-bar"],
            ns.default,
        ].join(",");
        const bumped = re["ns-x"].bump();
        const after = [
            re["ns-x"].value,
            re["re-exported"],
            ns["foo-bar"],
            re.fb,
            bumped,
        ].join(",");
        const localDefault = 123;
        export { localDefault as default, localDefault as "entry-alias" };
        export { before, after };
        export { before as "before-copy" };
        "#;
    let ns = rt
        .eval_module(realm, "", "./entry.js", Some(entry), false)
        .expect("entry module");
    rt.drain_microtasks(realm).expect("drain");
    assert_eq!(eval_out(&mut rt, ns, "default"), "123");
    assert_eq!(eval_out(&mut rt, ns, "entry-alias"), "123");
    assert_eq!(
        eval_out(&mut rt, ns, "before-copy"),
        "42,1,9,1,9,1,42,1,1,42"
    );
    assert_eq!(eval_out(&mut rt, ns, "before"), "42,1,9,1,9,1,42,1,1,42");
    assert_eq!(eval_out(&mut rt, ns, "after"), "2,2,2,2,2");
}

#[test]
fn module_string_export_names_parse_and_validate() {
    let mut rt = Runtime::new(Box::new(ModuleHooks::new(&[(
        "./m.js",
        r#"export const x = 1;"#,
    )])));
    let realm = rt.default_realm();
    // String module export names require a `from` clause when used as locals.
    let err = rt
        .eval_module(
            realm,
            "",
            "./bad.js",
            Some(r#"export { "foo-bar" };"#),
            false,
        )
        .expect_err("expected SyntaxError");
    assert!(
        matches!(err, VmError::SyntaxError(_)),
        "expected SyntaxError, got {err:?}"
    );
    let err = rt
        .eval_module(
            realm,
            "",
            "./bad2.js",
            Some(r#"import { "foo-bar" } from "./m.js";"#),
            false,
        )
        .expect_err("expected SyntaxError");
    assert!(
        matches!(err, VmError::SyntaxError(_)),
        "expected SyntaxError, got {err:?}"
    );
    // Reserved words are valid ModuleExportName aliases.
    let ns = rt
        .eval_module(
            realm,
            "",
            "./keywords.js",
            Some(r#"const x = 1; export { x as if, x as default };"#),
            false,
        )
        .expect("reserved-word alias module");
    rt.drain_microtasks(realm).expect("drain");
    assert_eq!(eval_out(&mut rt, ns, "if"), "1");
    assert_eq!(eval_out(&mut rt, ns, "default"), "1");
}

#[test]
fn for_in_destructuring_declarations_and_assignments() {
    for stress_gc in [false, true] {
        let mut rt = make_rt(stress_gc);
        let realm = rt.default_realm();
        let out = eval_string(
            &mut rt,
            realm,
            r#"
            const out = [];
            for (const [k] in { a: 1, b: 2 }) {
                out.push("const-array:" + k);
            }
            for (let { length } in { abc: 1, de: 2 }) {
                out.push("let-obj:" + length);
            }
            for (let { x = "d" } in { a: 1 }) {
                out.push("default:" + x);
            }
            for (const [first, second = "!", ...rest] in { ab: 1, abcd: 2, z: 3 }) {
                out.push("rest:" + first + ":" + second + ":" + rest.join(""));
            }
            for (var [a] in { z: 1 }) {
                out.push("var-array:" + a);
            }
            out.push("hoisted:" + a);
            let p, q;
            for ([p, q] in { xy: 1 }) {
                out.push("assign-array:" + p + q);
            }
            let keyLen;
            for ({ length: keyLen } in { abc: 1 }) {
                out.push("assign-obj:" + keyLen);
            }
            const holder = {};
            for (holder.prop in { q: 1 }) {
                out.push("member:" + holder.prop);
            }
            const fns = [];
            for (let [ch] in { a: 1, b: 2 }) {
                fns.push(() => ch);
            }
            out.push("closures:" + fns.map((f) => f()).join(""));
            out.join("|");
            "#,
        );
        assert_eq!(
            out,
            "const-array:a|const-array:b|let-obj:3|let-obj:2|default:d|rest:a:b:|rest:a:b:cd|rest:z:!:|var-array:z|hoisted:z|assign-array:xy|assign-obj:3|member:q|closures:ab"
        );

        // Destructuring in for-in heads requires a valid assignment target.
        assert_syntax_error(&mut rt, realm, "for (a = 1 in {}) {}");
        assert_syntax_error(&mut rt, realm, "for (1 in {}) {}");
        // const bindings created by for-in destructuring are immutable.
        assert_syntax_error(
            &mut rt,
            realm,
            r#"for (const [c] in { a: 1 }) { c = "x"; }"#,
        );
    }
}
