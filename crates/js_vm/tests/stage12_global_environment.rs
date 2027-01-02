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

#[test]
fn global_this_is_the_global_environment() {
    let mut rt = make_rt();
    let realm = rt.default_realm();
    rt.set_global_str(realm, "hostValue", JsValue::from_int32(7));

    let out = eval_string(
        &mut rt,
        realm,
        r#"
        var scriptVar = 1;
        function scriptFn() { return 2; }

        const builtinsOk =
            globalThis.Object === Object &&
            globalThis.console === console &&
            globalThis.Promise === Promise &&
            globalThis.globalThis === globalThis;

        const objectDesc = Object.getOwnPropertyDescriptor(globalThis, "Object");
        const builtinFlags =
            objectDesc.writable === true &&
            objectDesc.enumerable === false &&
            objectDesc.configurable === true;

        const nanDesc = Object.getOwnPropertyDescriptor(globalThis, "NaN");
        const undefinedDesc = Object.getOwnPropertyDescriptor(globalThis, "undefined");
        const constantFlags =
            nanDesc.writable === false &&
            nanDesc.enumerable === false &&
            nanDesc.configurable === false &&
            undefinedDesc.writable === false &&
            undefinedDesc.enumerable === false &&
            undefinedDesc.configurable === false;

        const varDesc = Object.getOwnPropertyDescriptor(globalThis, "scriptVar");
        const varFlags =
            varDesc.value === 1 &&
            varDesc.writable === true &&
            varDesc.enumerable === true &&
            varDesc.configurable === false;

        globalThis.dynamicProp = 5;
        const dynamicVisible = dynamicProp === 5;
        dynamicProp = 6;
        const dynamicUpdated = globalThis.dynamicProp === 6;

        const varVisible =
            globalThis.scriptVar === 1 &&
            scriptVar === 1 &&
            globalThis.scriptFn === scriptFn;
        const hostVisible = globalThis.hostValue === 7 && hostValue === 7;
        const consoleNotEnumerable = Object.keys(globalThis).indexOf("console") === -1;

        [
            builtinsOk,
            builtinFlags,
            constantFlags,
            varFlags,
            dynamicVisible,
            dynamicUpdated,
            varVisible,
            hostVisible,
            consoleNotEnumerable,
        ].join(",");
        "#,
    );
    assert_eq!(out, "true,true,true,true,true,true,true,true,true");
}

#[test]
fn missing_identifier_reads_and_sloppy_assignment() {
    let mut rt = make_rt();
    let realm = rt.default_realm();

    let out = eval_string(
        &mut rt,
        realm,
        r#"
        let readThrew = false;
        try {
            completelyMissing;
        } catch (e) {
            readThrew = e instanceof ReferenceError && e.name === "ReferenceError";
        }
        const typeofMissing = typeof completelyMissing === "undefined";
        const typeofOtherMissing = typeof anotherMissing;
        const propertyUndefined = globalThis.completelyMissing === undefined;

        let assignResult = false;
        let assignThrew = false;
        try {
            sloppyNewGlobal = 123;
            assignResult = true;
        } catch (e) {
            assignThrew = true;
        }
        const sloppyVisible =
            sloppyNewGlobal === 123 && globalThis.sloppyNewGlobal === 123;
        const desc = Object.getOwnPropertyDescriptor(globalThis, "sloppyNewGlobal");
        const sloppyFlags =
            desc.value === 123 && desc.writable && desc.enumerable && desc.configurable;

        let deleteMissing = false;
        try {
            deleteMissing = delete completelyMissing;
        } catch (e) {}
        var scriptVar = 1;
        let deleteVar = true;
        try {
            deleteVar = delete scriptVar;
        } catch (e) {}
        let lexicalTemp = 1;
        let deleteLexical = true;
        try {
            deleteLexical = delete lexicalTemp;
        } catch (e) {}

        [
            readThrew,
            typeofMissing,
            typeofOtherMissing,
            propertyUndefined,
            assignResult,
            !assignThrew,
            sloppyVisible,
            sloppyFlags,
            deleteMissing,
            deleteVar,
            deleteLexical,
        ].join("|");
        "#,
    );
    assert_eq!(
        out,
        "true|true|undefined|true|true|true|true|true|true|false|false"
    );
}

#[test]
fn script_top_level_lexicals_persist_without_becoming_global_properties() {
    let mut rt = make_rt();
    let realm = rt.default_realm();

    let first = eval_string(
        &mut rt,
        realm,
        r#"
        let persistentLet = 40;
        const persistentConst = 2;
        class PersistentClass {
            value() { return 3; }
        }
        let { pickedA, pickedB = 7 } = { pickedA: 5 };
        let [arrA, arrB] = [10, 20];
        [
            persistentLet,
            persistentConst,
            new PersistentClass().value(),
            pickedA,
            pickedB,
            arrA,
            arrB,
        ].join("|");
        "#,
    );
    assert_eq!(first, "40|2|3|5|7|10|20");

    let second = eval_string(
        &mut rt,
        realm,
        "persistentLet + persistentConst + pickedA + pickedB + arrA + arrB;",
    );
    assert_eq!(second, "84");

    let globals = eval_string(
        &mut rt,
        realm,
        r#"
        [
            typeof globalThis.persistentLet,
            typeof globalThis.persistentConst,
            typeof globalThis.PersistentClass,
            typeof globalThis.pickedA,
            persistentLet,
            persistentConst,
        ].join("|");
        "#,
    );
    assert_eq!(globals, "undefined|undefined|undefined|undefined|40|2");
}

#[test]
fn script_top_level_const_assignment_throws_type_error() {
    let mut rt = make_rt();
    let realm = rt.default_realm();

    let out = eval_string(
        &mut rt,
        realm,
        r#"
        const topConst = 1;
        const bump = 1;
        function check() {
            const results = [];
            try {
                topConst = 2;
                results.push("no-throw");
            } catch (e) {
                results.push(e instanceof TypeError ? "TypeError" : e.name);
            }
            try {
                bump += 1;
                results.push("no-throw");
            } catch (e) {
                results.push(e instanceof TypeError ? "TypeError" : e.name);
            }
            try {
                bump++;
                results.push("no-throw");
            } catch (e) {
                results.push(e instanceof TypeError ? "TypeError" : e.name);
            }
            return results.join(",") + ":" + topConst + ":" + bump;
        }
        check();
        "#,
    );
    assert_eq!(out, "TypeError,TypeError,TypeError:1:1");

    let err = rt
        .eval_script(realm, "const directConst = 1; directConst = 2;", false)
        .expect_err("top-level const assignment must throw");
    assert_error_name(&mut rt, err, "TypeError");
}

#[test]
fn script_top_level_tdz_and_shadowing() {
    let mut rt = make_rt();
    let realm = rt.default_realm();

    let out = eval_string(
        &mut rt,
        realm,
        r#"
        function readBeforeInit() {
            try {
                return tdzTarget;
            } catch (e) {
                return e instanceof ReferenceError ? "ReferenceError" : e.name;
            }
        }
        function typeofBeforeInit() {
            try {
                return typeof tdzTarget;
            } catch (e) {
                return e instanceof ReferenceError ? "ReferenceError" : e.name;
            }
        }
        const beforeRead = readBeforeInit();
        const beforeTypeof = typeofBeforeInit();
        let tdzTarget = 42;
        [beforeRead, beforeTypeof, tdzTarget].join("|");
        "#,
    );
    assert_eq!(out, "ReferenceError|ReferenceError|42");

    let self_ref = rt
        .eval_script(realm, "let selfRef = selfRef;", false)
        .expect_err("self reference in initializer must throw");
    assert_error_name(&mut rt, self_ref, "ReferenceError");

    // A top-level lexical shadows a configurable global property; reading it
    // before initialization must still hit the TDZ binding, not the property.
    let mut rt = make_rt();
    let realm = rt.default_realm();
    rt.set_global_str(realm, "shadowed", JsValue::from_int32(9));
    let out = eval_string(
        &mut rt,
        realm,
        r#"
        function readShadow() {
            try {
                return shadowed;
            } catch (e) {
                return e.name;
            }
        }
        const before = readShadow();
        let shadowed = 1;
        [before, shadowed, globalThis.shadowed].join(",");
        "#,
    );
    assert_eq!(out, "ReferenceError,1,9");
}

#[test]
fn script_redeclaration_conflicts_are_syntax_errors() {
    let mut rt = make_rt();
    let realm = rt.default_realm();

    for src in [
        "let dup; let dup;",
        "let dup; var dup;",
        "var dup; let dup;",
        "const dup = 1; function dup() {}",
        "function dup() {} const dup = 1;",
        "let dup; class dup {}",
        "let [dup, dup] = [1, 2];",
    ] {
        let err = rt
            .eval_script(realm, src, false)
            .expect_err(&format!("expected SyntaxError for {src:?}"));
        assert!(
            matches!(err, VmError::SyntaxError(_)),
            "expected SyntaxError for {src:?}, got {err:?}"
        );
    }

    // Duplicate var/function declarations remain valid.
    let ok = eval_string(
        &mut rt,
        realm,
        "var again = 1; var again = 2; function f() { return 1; } function f() { return 2; } again + f();",
    );
    assert_eq!(ok, "4");

    // Conflicts across scripts in the same realm are also SyntaxErrors.
    let mut rt = make_rt();
    let realm = rt.default_realm();
    eval_value(&mut rt, realm, "let crossLex = 1;");
    for src in [
        "let crossLex = 2;",
        "const crossLex = 2;",
        "var crossLex = 2;",
        "function crossLex() {}",
    ] {
        let err = rt
            .eval_script(realm, src, false)
            .expect_err(&format!("expected SyntaxError for {src:?}"));
        assert!(
            matches!(err, VmError::SyntaxError(_)),
            "expected SyntaxError for {src:?}, got {err:?}"
        );
    }

    // Existing non-configurable global vars also conflict with lexical declarations,
    // while configurable properties may be shadowed.
    let mut rt = make_rt();
    let realm = rt.default_realm();
    eval_value(
        &mut rt,
        realm,
        "var existingVar = 1; globalThis.configurableProp = 2;",
    );
    let err = rt
        .eval_script(realm, "let existingVar = 2;", false)
        .expect_err("let must not redeclare a global var");
    assert!(
        matches!(err, VmError::SyntaxError(_)),
        "expected SyntaxError, got {err:?}"
    );
    let out = eval_string(
        &mut rt,
        realm,
        "let configurableProp = 3; [configurableProp, globalThis.configurableProp].join(',');",
    );
    assert_eq!(out, "3,2");
}

#[test]
fn global_lexical_objects_survive_gc() {
    for stress in [false, true] {
        let mut rt = make_rt();
        rt.set_stress_gc(stress);
        let realm = rt.default_realm();
        eval_value(
            &mut rt,
            realm,
            "let kept = { marker: 123 }; const keptList = [1, 2, 3];",
        );
        rt.collect_garbage();
        let out = eval_string(&mut rt, realm, "kept.marker + keptList.length;");
        assert_eq!(out, "126", "stress={stress}");

        let out = eval_string(
            &mut rt,
            realm,
            r#"
            let target = { v: 1 };
            for (let i = 0; i < 40; i++) {
                target = { v: target.v + 1 };
            }
            target.v;
            "#,
        );
        assert_eq!(out, "41", "stress={stress}");
        rt.collect_garbage();
        let out = eval_string(&mut rt, realm, "target.v;");
        assert_eq!(out, "41", "stress={stress}");

        // Mutate a global lexical while incremental marking is in progress.
        if !stress {
            let _ = rt.gc_step(1);
            eval_value(&mut rt, realm, "let incremental = { v: 1 };");
            let _ = rt.gc_step(1);
            eval_value(&mut rt, realm, "incremental = { v: 7 };");
            while !rt.gc_step(1) {}
            let out = eval_string(&mut rt, realm, "incremental.v;");
            assert_eq!(out, "7");
        }
    }
}

#[test]
fn module_top_level_var_and_lexical_bindings_stay_local() {
    let mut rt = make_rt();
    let realm = rt.default_realm();
    let ns = rt
        .eval_module(
            realm,
            "",
            "https://example.test/lexical-module.js",
            Some(
                "var moduleVar = 1; let moduleLet = 2; const moduleConst = 3; \
                 export const out = moduleVar + moduleLet + moduleConst;",
            ),
            false,
        )
        .expect("module eval should succeed");
    let out = rt
        .get_object_prop_str(realm, ns, "out")
        .expect("module namespace get");
    assert_eq!(rt.format_value(out), "6");

    let check = eval_string(
        &mut rt,
        realm,
        "[typeof moduleVar, typeof moduleLet, typeof moduleConst, typeof globalThis.moduleVar].join(',');",
    );
    assert_eq!(check, "undefined,undefined,undefined,undefined");
}
