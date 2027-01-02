use js_vm::{BufferHostHooks, JsValue, RealmId, Runtime, VmError};

fn make_rt() -> Runtime {
    Runtime::new(Box::new(BufferHostHooks::default()))
}

fn eval_value(rt: &mut Runtime, realm: RealmId, src: &str) -> JsValue {
    match rt.eval_script(realm, src, false) {
        Ok(v) => v,
        Err(e) => panic!("eval failed: {} for source:\n{src}", rt.format_error(&e)),
    }
}

fn eval_string(rt: &mut Runtime, realm: RealmId, src: &str) -> String {
    let value = eval_value(rt, realm, src);
    rt.format_value(value)
}

fn assert_error_name(rt: &mut Runtime, err: VmError, expected: &str) {
    match err {
        VmError::Throw(v) => {
            let text = rt.format_value(v);
            assert!(
                text.starts_with(expected),
                "expected {expected}, got {text:?}"
            );
        }
        VmError::TypeError(_) if expected == "TypeError" => {}
        VmError::ReferenceError(_) if expected == "ReferenceError" => {}
        VmError::SyntaxError(_) if expected == "SyntaxError" => {}
        other => panic!("expected {expected}, got {other:?}"),
    }
}

fn assert_syntax_error(rt: &mut Runtime, realm: RealmId, src: &str) {
    let err = rt
        .eval_script(realm, src, false)
        .err()
        .unwrap_or_else(|| panic!("expected SyntaxError for {src:?}"));
    assert!(
        matches!(err, VmError::SyntaxError(_)),
        "expected SyntaxError for {src:?}, got {err:?}"
    );
}

#[test]
fn strict_undeclared_assignment_throws_and_sloppy_creates_global() {
    let mut rt = make_rt();
    let realm = rt.default_realm();

    let out = eval_string(
        &mut rt,
        realm,
        r#"
        "use strict";
        let threw = false;
        try {
            strictUndeclaredTarget = 1;
        } catch (e) {
            threw = e instanceof ReferenceError && e.name === "ReferenceError";
        }
        const notCreated =
            typeof strictUndeclaredTarget === "undefined" &&
            !("strictUndeclaredTarget" in globalThis);
        [threw, notCreated, typeof strictUndeclaredTarget].join(",");
        "#,
    );
    assert_eq!(out, "true,true,undefined");

    let err = rt
        .eval_script(realm, "\"use strict\"; strictUndeclaredDirect = 2;", false)
        .expect_err("strict assignment to undeclared binding must throw");
    assert_error_name(&mut rt, err, "ReferenceError");

    let out = eval_string(
        &mut rt,
        realm,
        r#"
        sloppyCreated = 123;
        const desc = Object.getOwnPropertyDescriptor(globalThis, "sloppyCreated");
        [
            sloppyCreated === 123 && globalThis.sloppyCreated === 123,
            desc.value === 123 && desc.writable === true &&
                desc.enumerable === true && desc.configurable === true,
        ].join(",");
        "#,
    );
    assert_eq!(out, "true,true");
}

#[test]
fn strict_and_sloppy_this_binding() {
    let mut rt = make_rt();
    let realm = rt.default_realm();

    let strict_out = eval_string(
        &mut rt,
        realm,
        r#"
        "use strict";
        function strictThis() { return this; }
        function nested() {
            function inner() { return this; }
            return inner();
        }
        class C {
            method() { return this; }
        }
        const extracted = new C().method;
        [
            strictThis() === undefined,
            strictThis.call(null) === null,
            strictThis.apply(undefined) === undefined,
            nested() === undefined,
            extracted() === undefined,
            new C().method() instanceof C,
        ].join(",");
        "#,
    );
    assert_eq!(strict_out, "true,true,true,true,true,true");

    let sloppy_out = eval_string(
        &mut rt,
        realm,
        r#"
        function sloppyThis() { return this; }
        const obj = { m: sloppyThis };
        const calledWithNull = sloppyThis.call(null);
        [
            sloppyThis() === globalThis,
            calledWithNull === globalThis,
            obj.m() === obj,
        ].join(",");
        "#,
    );
    assert_eq!(sloppy_out, "true,true,true");

    // Strictness is inherited by nested functions but does not leak to siblings.
    let mixed = eval_string(
        &mut rt,
        realm,
        r#"
        function strictOuter() {
            "use strict";
            function inner() { return this; }
            return inner();
        }
        function sloppyOuter() { return this; }
        [strictOuter() === undefined, sloppyOuter() === globalThis].join(",");
        "#,
    );
    assert_eq!(mixed, "true,true");
}

#[test]
fn strict_readonly_getter_only_and_delete_semantics() {
    let mut rt = make_rt();
    let realm = rt.default_realm();

    let out = eval_string(
        &mut rt,
        realm,
        r#"
        const obj = {};
        Object.defineProperty(obj, "ro", {
            value: 1,
            writable: false,
            enumerable: true,
            configurable: false,
        });
        Object.defineProperty(obj, "getterOnly", {
            get() { return 5; },
            enumerable: true,
            configurable: true,
        });
        Object.defineProperty(globalThis, "strictGlobalRo", {
            value: 7,
            writable: false,
            configurable: true,
        });

        function strictCheck() {
            "use strict";
            let roThrew = false;
            let getterThrew = false;
            let globalThrew = false;
            let deleteThrew = false;
            let deleteOk = false;
            try { obj.ro = 2; } catch (e) { roThrew = e instanceof TypeError; }
            try { obj.getterOnly = 3; } catch (e) { getterThrew = e instanceof TypeError; }
            try { strictGlobalRo = 8; } catch (e) { globalThrew = e instanceof TypeError; }
            try { delete obj.ro; } catch (e) { deleteThrew = e instanceof TypeError; }
            try { delete obj.getterOnly; deleteOk = true; } catch (e) {}
            return [
                roThrew,
                getterThrew,
                globalThrew,
                deleteThrew,
                deleteOk,
                obj.ro,
                obj.getterOnly === undefined,
                strictGlobalRo,
            ].join(",");
        }

        function sloppyCheck() {
            let roThrew = false;
            let getterThrew = false;
            let deleteResult = null;
            try { obj.ro = 2; } catch (e) { roThrew = true; }
            try { obj.getterOnly = 3; } catch (e) { getterThrew = true; }
            try { deleteResult = delete obj.ro; } catch (e) { deleteResult = "threw"; }
            return [
                roThrew,
                getterThrew,
                deleteResult,
                obj.ro,
                obj.getterOnly,
            ].join(",");
        }

        // Sloppy runs before strict so the configurable getter property is
        // still present for the sloppy checks.
        const sloppy = sloppyCheck();
        const strict = strictCheck();
        sloppy + "|" + strict;
        "#,
    );
    assert_eq!(
        out,
        "false,false,false,1,5|true,true,true,true,true,1,true,7"
    );

    // A non-configurable builtin on the global object is not deletable in strict mode.
    let out = eval_string(
        &mut rt,
        realm,
        r#"
        "use strict";
        let threw = false;
        try {
            delete globalThis.NaN;
        } catch (e) {
            threw = e instanceof TypeError;
        }
        threw;
        "#,
    );
    assert_eq!(out, "true");
}

#[test]
fn strict_early_errors_are_syntax_errors() {
    let mut rt = make_rt();
    let realm = rt.default_realm();

    let invalid = [
        "\"use strict\"; eval = 1;",
        "\"use strict\"; arguments = 1;",
        "\"use strict\"; eval += 1;",
        "\"use strict\"; eval++;",
        "\"use strict\"; --arguments;",
        "\"use strict\"; var eval = 1;",
        "\"use strict\"; let arguments = 1;",
        "\"use strict\"; function eval() {}",
        "\"use strict\"; function f(eval) {}",
        "\"use strict\"; var f = function arguments() {};",
        "\"use strict\"; try {} catch (eval) {}",
        "\"use strict\"; [eval] = [1];",
        "\"use strict\"; ({ a: arguments } = {});",
        "\"use strict\"; for (eval of []) {}",
        "\"use strict\"; for (arguments in {}) {}",
        "\"use strict\"; delete missingIdentifier;",
        "\"use strict\"; delete (missingIdentifier);",
        "\"use strict\"; function f(a, a) {}",
        "\"use strict\"; function f({ a }, a) {}",
        "function f(a, a = 1) {}",
        "\"use strict\"; function f(a = 1) { \"use strict\"; }",
        "\"use strict\"; var implements = 1;",
        "\"use strict\"; var interface = 1;",
        "\"use strict\"; var package = 1;",
        "\"use strict\"; var private = 1;",
        "\"use strict\"; var protected = 1;",
        "\"use strict\"; var public = 1;",
        "\"use strict\"; var static = 1;",
        "\"use strict\"; function f(static) {}",
        "\"use strict\"; var x = static;",
        "\"use strict\"; const x = 010;",
        "\"use strict\"; const x = 08;",
        "\"use strict\"; const s = \"\\1\";",
        "\"use strict\"; const s = \"\\01\";",
        "function f() { \"use strict\"; eval = 1; }",
        "function f() { \"use strict\"; delete x; }",
        "function f() { \"use strict\"; var arguments = 1; }",
    ];
    for src in invalid {
        assert_syntax_error(&mut rt, realm, src);
    }

    // Non-simple parameter lists reject duplicate names even without strict mode.
    assert_syntax_error(&mut rt, realm, "function f(a, a = 1) {}");
    assert_syntax_error(&mut rt, realm, "function f(a, ...a) {}");

    // Escaped or parenthesized string literals are not strict directives, and a
    // directive after an ordinary statement is not in the prologue.
    let out = eval_string(
        &mut rt,
        realm,
        r#"
        "use\x20strict";
        escapedDirectiveAssignment = 1;
        ("use strict");
        parenthesizedAssignment = 2;
        var before = 1;
        "use strict";
        lateDirectiveAssignment = 3;
        [
            escapedDirectiveAssignment,
            parenthesizedAssignment,
            lateDirectiveAssignment,
            globalThis.escapedDirectiveAssignment,
            globalThis.parenthesizedAssignment,
            globalThis.lateDirectiveAssignment,
        ].join(",");
        "#,
    );
    assert_eq!(out, "1,2,3,1,2,3");

    // Sloppy mode still accepts these names and legacy octal syntax.
    let sloppy_ok = eval_string(
        &mut rt,
        realm,
        r#"
        var static = 1;
        function f(a, a) { return a; }
        var octal = 010;
        var escape = "\1";
        [static, typeof f(1, 2), typeof octal, typeof escape].join(",");
        "#,
    );
    assert_eq!(sloppy_ok, "1,number,number,string");
}

#[test]
fn strict_eval_inherits_callers_strictness() {
    let mut rt = make_rt();
    let realm = rt.default_realm();

    let out = eval_string(
        &mut rt,
        realm,
        r#"
        let strictEvalThrew = false;
        function strictCaller() {
            "use strict";
            try {
                eval("strictEvalTarget = 1");
            } catch (e) {
                strictEvalThrew = e instanceof ReferenceError;
            }
            return typeof strictEvalTarget === "undefined";
        }
        let ownDirectiveThrew = false;
        function sloppyCaller() {
            try {
                eval("\"use strict\"; strictEvalInner = 1");
            } catch (e) {
                ownDirectiveThrew = e instanceof ReferenceError;
            }
            eval("sloppyEvalTarget = 2");
            return globalThis.sloppyEvalTarget;
        }
        let parseErrorThrew = false;
        function strictParseCaller() {
            "use strict";
            try {
                eval("var eval = 1;");
            } catch (e) {
                parseErrorThrew = e instanceof SyntaxError;
            }
            return parseErrorThrew;
        }
        const strictResult = strictCaller();
        const sloppyResult = sloppyCaller();
        const ownResult = ownDirectiveThrew;
        const parseResult = strictParseCaller();
        [
            strictEvalThrew,
            strictResult,
            ownResult,
            sloppyResult === 2,
            parseResult,
            parseErrorThrew,
        ].join(",");
        "#,
    );
    assert_eq!(out, "true,true,true,true,true,true");
}

#[test]
fn strict_arguments_do_not_alias_parameters_and_typeof_is_safe() {
    let mut rt = make_rt();
    let realm = rt.default_realm();

    let out = eval_string(
        &mut rt,
        realm,
        r#"
        "use strict";
        function mutateArg(a) {
            arguments[0] = 99;
            return a;
        }
        function mutateParam(a) {
            a = 7;
            return arguments[0];
        }
        [
            mutateArg(5),
            mutateParam(5),
            typeof missingStrictBinding === "undefined",
            typeof missingStrictBinding,
        ].join(",");
        "#,
    );
    assert_eq!(out, "5,5,true,undefined");
}

#[test]
fn modules_and_classes_are_always_strict() {
    let mut rt = make_rt();
    let realm = rt.default_realm();

    let ns = rt
        .eval_module(
            realm,
            "",
            "https://example.test/strict-module.js",
            Some(
                r#"
                let threw = false;
                try {
                    moduleStrictUndeclared = 1;
                } catch (e) {
                    threw = e instanceof ReferenceError;
                }
                function moduleFn() { return this; }
                export const strictAssignmentThrew = threw;
                export const bareThisIsUndefined = moduleFn() === undefined;
                export const topLevelThisIsUndefined = this === undefined;
                export const typeofSafe = typeof moduleMissing === "undefined";
                "#,
            ),
            false,
        )
        .expect("module eval should succeed");
    for (key, expected) in [
        ("strictAssignmentThrew", "true"),
        ("bareThisIsUndefined", "true"),
        ("topLevelThisIsUndefined", "true"),
        ("typeofSafe", "true"),
    ] {
        let value = rt
            .get_object_prop_str(realm, ns, key)
            .unwrap_or_else(|_| panic!("missing module export {key}"));
        assert_eq!(rt.format_value(value), expected, "export {key}");
    }

    // Module parse errors: reserved strict names and legacy octal are rejected.
    for src in [
        "var eval = 1; export const x = 1;",
        "var static = 1; export const x = 1;",
        "const x = 010; export const y = x;",
        "delete missingIdentifier; export const x = 1;",
    ] {
        let err = rt
            .eval_module(
                realm,
                "",
                "https://example.test/bad-module.js",
                Some(src),
                false,
            )
            .expect_err(&format!("expected SyntaxError for module {src:?}"));
        assert!(
            matches!(err, VmError::SyntaxError(_)),
            "expected SyntaxError for {src:?}, got {err:?}"
        );
    }

    let out = eval_string(
        &mut rt,
        realm,
        r#"
        let methodThrew = false;
        class StrictMethods {
            method() {
                try {
                    classStrictUndeclared = 1;
                } catch (e) {
                    methodThrew = e instanceof ReferenceError;
                }
            }
            field = (() => {
                try {
                    fieldStrictUndeclared = 1;
                    return false;
                } catch (e) {
                    return e instanceof ReferenceError;
                }
            })();
            static {
                try {
                    staticBlockStrictUndeclared = 1;
                    this.staticBlockOk = false;
                } catch (e) {
                    this.staticBlockOk = e instanceof ReferenceError;
                }
            }
        }
        const inst = new StrictMethods();
        inst.method();
        const extracted = inst.method;
        function bareMethodCheck() {
            return extracted.call(undefined) === undefined;
        }
        [
            methodThrew,
            inst.field,
            StrictMethods.staticBlockOk,
            bareMethodCheck(),
            typeof classStrictUndeclared === "undefined" &&
                typeof fieldStrictUndeclared === "undefined" &&
                typeof staticBlockStrictUndeclared === "undefined",
        ].join(",");
        "#,
    );
    assert_eq!(out, "true,true,true,true,true");
}

#[test]
fn parser_rejects_illegal_script_and_context_constructs() {
    let mut rt = make_rt();
    let realm = rt.default_realm();

    for src in [
        "import x from \"m\";",
        "import \"side\";",
        "export const x = 1;",
        "export default 1;",
        "function f() { import x from \"m\"; }",
        "{ export const x = 1; }",
        "return;",
        "return 1;",
        "await 1;",
        "function f() { await 1; }",
        "yield 1;",
        "function f() { yield 1; }",
        "function* g() { function inner() { yield 1; } }",
        "async function f() { function inner() { await 1; } }",
        "import.meta.url;",
    ] {
        assert_syntax_error(&mut rt, realm, src);
    }

    // Dynamic import remains valid in scripts.
    assert!(rt.compile("const p = import(\"m\");", false).is_ok());
    // Module declarations and import.meta remain valid in modules.
    assert!(rt
        .compile_module("import.meta.url; export const x = 1;", false)
        .is_ok());

    // Module top-level return is also a parse error.
    let err = rt
        .eval_module(
            realm,
            "",
            "https://example.test/return-module.js",
            Some("export const x = 1; return;"),
            false,
        )
        .expect_err("top-level return in module must fail");
    assert!(matches!(err, VmError::SyntaxError(_)));

    // Scripts with import declarations passed through compile_module are fine,
    // while module declarations are rejected by the script compiler.
    let err = rt
        .compile("import x from \"m\";", false)
        .expect_err("script compile must reject import declarations");
    assert!(err.starts_with("SyntaxError:"));
}
