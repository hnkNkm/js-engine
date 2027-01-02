use js_vm::{BufferHostHooks, JsValue, RealmId, Runtime, VmError};

fn make_rt(stress_gc: bool) -> Runtime {
    let mut rt = Runtime::new(Box::new(BufferHostHooks::default()));
    rt.set_stress_gc(stress_gc);
    rt
}

fn eval_value(rt: &mut Runtime, realm: RealmId, src: &str) -> JsValue {
    rt.eval_script(realm, src, false)
        .unwrap_or_else(|e| panic!("eval failed: {} for source:\n{src}", rt.format_error(&e)))
}

fn eval_string(rt: &mut Runtime, realm: RealmId, src: &str) -> String {
    let value = eval_value(rt, realm, src);
    rt.format_value(value)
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

fn run_async_script(rt: &mut Runtime, realm: RealmId, src: &str) -> String {
    eval_value(rt, realm, src);
    rt.drain_microtasks(realm)
        .unwrap_or_else(|e| panic!("drain failed: {}", rt.format_error(&e)));
    eval_string(rt, realm, "globalThis.__out.join('|')")
}

#[test]
fn with_shadowing_prototype_and_nested_scopes() {
    for stress_gc in [false, true] {
        let mut rt = make_rt(stress_gc);
        let realm = rt.default_realm();
        let out = eval_string(
            &mut rt,
            realm,
            r#"
            var log = [];
            var proto = { p: 10 };
            var o = Object.create(proto);
            o.a = 1;
            o.b = 2;
            var a = 99;
            with (o) {
                log.push(a, p, typeof missing);
                a = 3;
                b = 4;
                c = 5;
            }
            log.push(o.a, o.b, a, typeof c, c);
            var o2 = { x: 1 };
            var outerX = 10;
            with (o2) {
                log.push(x);
                x = 2;
            }
            log.push(o2.x, outerX);
            var nestedA = { n: "A" };
            var nestedB = { n: "B" };
            with (nestedA) {
                log.push(n);
                with (nestedB) {
                    log.push(n);
                    n = "B2";
                }
                log.push(n, nestedB.n);
            }
            with (o2) {
                with ({ x: 7 }) {
                    log.push(x);
                }
                log.push(x);
            }
            log.join("|");
            "#,
        );
        assert_eq!(
            out, "1|10|undefined|3|4|99|number|5|1|2|10|A|B|A|B2|7|2",
            "stress_gc={stress_gc}"
        );
    }
}

#[test]
fn with_symbol_unscopables_variants() {
    for stress_gc in [false, true] {
        let mut rt = make_rt(stress_gc);
        let realm = rt.default_realm();
        let out = eval_string(
            &mut rt,
            realm,
            r#"
            var log = [];
            var v = 1;
            with ({ v: 2, [Symbol.unscopables]: { v: true } }) { log.push(v); }
            var w = 1;
            with ({ w: 2, [Symbol.unscopables]: { w: false } }) { log.push(w); }
            var t = 1;
            with ({ t: 2, [Symbol.unscopables]: { t: 1 } }) { log.push(t); }
            var u = 1;
            with ({ u: 2, [Symbol.unscopables]: { u: 0 } }) { log.push(u); }
            var x = 1;
            with ({ x: 2, [Symbol.unscopables]: Object.create({ x: true }) }) { log.push(x); }
            var y = 1;
            with ({ y: 2, [Symbol.unscopables]: { y: {} } }) { log.push(y); }
            var z = 1;
            var unscopablesCalls = 0;
            with ({
                z: 2,
                get [Symbol.unscopables]() {
                    unscopablesCalls++;
                    return { z: true };
                },
            }) {
                log.push(z);
            }
            log.push(unscopablesCalls);
            var q = 1;
            with ({ q: 2, [Symbol.unscopables]: null }) { log.push(q); }
            var r = 1;
            with ({
                r: 2,
                [Symbol.unscopables]: {
                    get r() {
                        log.push("blockedGetter");
                        return true;
                    },
                },
            }) {
                log.push(r);
            }
            log.push(typeof Symbol.unscopables, String(Symbol.unscopables));
            log.join("|");
            "#,
        );
        assert_eq!(
            out, "1|2|1|2|1|1|1|1|2|blockedGetter|1|symbol|Symbol(Symbol.unscopables)",
            "stress_gc={stress_gc}"
        );
    }
}

#[test]
fn with_assignment_update_delete_typeof_and_proxy_order() {
    for stress_gc in [false, true] {
        let mut rt = make_rt(stress_gc);
        let realm = rt.default_realm();
        let out = eval_string(
            &mut rt,
            realm,
            r#"
            var log = [];
            var target = { x: 1, y: 2 };
            var outerX = 10;
            with (target) {
                x = 3;
                log.push(x, outerX);
                x += 4;
                log.push(x);
                x++;
                log.push(x);
                log.push(delete y);
                log.push(typeof y);
                log.push(typeof missing);
            }
            log.push(target.x, outerX, typeof y);
            var protoD = { p: 1 };
            var child = Object.create(protoD);
            child.q = 2;
            with (child) {
                log.push(delete p, delete q);
            }
            log.push(protoD.p, "q" in child);
            var config = { d: 1, nc: 2 };
            Object.defineProperty(config, "nc", { value: 2, configurable: false });
            var d = 5;
            with (config) {
                log.push(delete d);
                log.push(delete nc);
            }
            log.push("d" in config, d, "nc" in config);
            var short = { value: 0 };
            var access = [];
            Object.defineProperty(short, "value", {
                get() {
                    access.push("get");
                    return 0;
                },
                set(v) {
                    access.push("set:" + v);
                },
            });
            with (short) {
                value ||= 5;
            }
            log.push(access.join(","));
            var thrower = {
                get t() {
                    throw new Error("typeof boom");
                },
            };
            try {
                with (thrower) {
                    typeof t;
                }
                log.push("no-throw");
            } catch (e) {
                log.push(e.message);
            }
            var proxyLog = [];
            var proxy = new Proxy(
                { p: 1 },
                {
                    has(t, k) {
                        proxyLog.push("has:" + String(k));
                        return Reflect.has(t, k);
                    },
                    get(t, k, r) {
                        proxyLog.push("get:" + String(k));
                        return Reflect.get(t, k, r);
                    },
                    set(t, k, v, r) {
                        proxyLog.push("set:" + String(k));
                        return Reflect.set(t, k, v, r);
                    },
                }
            );
            with (proxy) {
                p;
                p = 2;
            }
            log.push(proxyLog.join(","));
            log.join("|");
            "#,
        );
        assert_eq!(
            out,
            "3|10|7|8|true|undefined|undefined|8|10|undefined|true|true|1|false|true|false|false|5|true|get,set:5|typeof boom|has:p,get:Symbol(Symbol.unscopables),has:p,get:p,has:p,get:Symbol(Symbol.unscopables),has:p,set:p",
            "stress_gc={stress_gc}"
        );
    }
}

#[test]
fn with_closures_capture_environment() {
    for stress_gc in [false, true] {
        let mut rt = make_rt(stress_gc);
        let realm = rt.default_realm();
        let out = eval_string(
            &mut rt,
            realm,
            r#"
            var log = [];
            var o = { x: 1 };
            var f;
            with (o) {
                f = function () { return x; };
            }
            o.x = 2;
            log.push(f());
            function outerShadow() {
                var x = 1;
                var g;
                with ({ x: 2 }) { g = () => x; }
                return x + ":" + g();
            }
            log.push(outerShadow());
            var innerLocal;
            with ({ x: 2 }) {
                let x = 3;
                innerLocal = () => x;
            }
            log.push(innerLocal());
            function deep() {
                var x = 1;
                var o = { x: 2 };
                var g;
                with (o) {
                    g = function () { return function () { return x; }; };
                }
                return g()();
            }
            log.push(deep());
            function deleteFallback() {
                var x = 1;
                var o = { x: 2 };
                var g;
                with (o) { g = () => x; }
                var before = g();
                delete o.x;
                var after = g();
                return before + ":" + after;
            }
            log.push(deleteFallback());
            function addLater() {
                var o = {};
                var g;
                with (o) { g = () => y; }
                o.y = 9;
                return g();
            }
            log.push(addLater());
            function argsShadow() {
                var g;
                with ({ arguments: 42 }) { g = () => arguments; }
                return g();
            }
            log.push(argsShadow());
            function argsOuter() {
                var g;
                with ({}) { g = () => arguments[0]; }
                return g();
            }
            log.push(argsOuter(8));
            function strictClosure() {
                var o = {};
                Object.defineProperty(o, "x", { value: 1, writable: false });
                var result;
                with (o) {
                    result = (function () {
                        "use strict";
                        try {
                            x = 2;
                            return "no-throw";
                        } catch (e) {
                            return e.name;
                        }
                    })();
                }
                return result;
            }
            log.push(strictClosure());
            function closureBreak() {
                var g;
                outer: with ({ x: 1 }) {
                    g = () => x;
                    break outer;
                }
                return g();
            }
            log.push(closureBreak());
            log.join("|");
            "#,
        );
        assert_eq!(
            out, "2|1:2|3|2|2:1|9|42|8|TypeError|1",
            "stress_gc={stress_gc}"
        );
    }
}

#[test]
fn with_var_hoisting_function_declarations_and_completion() {
    for stress_gc in [false, true] {
        let mut rt = make_rt(stress_gc);
        let realm = rt.default_realm();
        let out = eval_string(
            &mut rt,
            realm,
            r#"
            var log = [];
            var o = { foo: 42 };
            with (o) {
                var foo = "set in with";
            }
            log.push(o.foo, typeof foo);
            var o2 = { x: 1 };
            with (o2) {
                var [x] = [2];
            }
            log.push(o2.x, typeof x);
            var o3 = { z: 1 };
            var z = 9;
            with (o3) {
                var z;
            }
            log.push(z, o3.z);
            function varInit() {
                var o = { x: 2 };
                with (o) {
                    var x = x + 1;
                }
                return o.x + ":" + typeof x;
            }
            log.push(varInit());
            function varNoProp() {
                with ({}) { var x = 5; }
                return x;
            }
            log.push(varNoProp());
            function blockFn() {
                with ({ x: 5 }) {
                    function inner() { return x; }
                    return inner();
                }
            }
            log.push(blockFn());
            function blockFnShadow() {
                with ({ f: 9 }) {
                    function f() { return 1; }
                    return typeof f + ":" + f();
                }
            }
            log.push(blockFnShadow());
            function forVar() {
                var o = { k: 1 };
                with (o) {
                    for (var k of [2, 3]) {}
                }
                return o.k + ":" + typeof k;
            }
            log.push(forVar());
            function forInVar() {
                var o = { k: 1 };
                with (o) {
                    for (var k in { a: 1, b: 2 }) {}
                }
                return o.k + ":" + typeof k;
            }
            log.push(forInVar());
            log.push("c1:" + eval("1; with({}) { }"));
            log.push("c2:" + eval("2; with({}) { 3; }"));
            log.push("c3:" + eval("1; do { 2; with({}) { 3; break; } 4; } while(false);"));
            log.push("c4:" + eval("5; do { 6; with({}) { break; } 7; } while(false);"));
            log.push("c5:" + eval("8; do { 9; with({}) { 10; continue; } 11; } while(false)"));
            log.push("c6:" + eval("12; do { 13; with({}) { continue; } 14; } while(false)"));
            log.join("|");
            "#,
        );
        assert_eq!(
            out,
            "set in with|undefined|2|undefined|9|1|3:undefined|5|5|function:1|3:undefined|b:undefined|c1:undefined|c2:3|c3:3|c4:undefined|c5:10|c6:undefined",
            "stress_gc={stress_gc}"
        );
    }
}

#[test]
fn with_control_flow_try_finally_and_labels() {
    for stress_gc in [false, true] {
        let mut rt = make_rt(stress_gc);
        let realm = rt.default_realm();
        let out = eval_string(
            &mut rt,
            realm,
            r#"
            var log = [];
            function tryFin() {
                try {
                    with ({ x: 1 }) { return x; }
                } finally {
                    log.push("finOutside:" + typeof x);
                }
            }
            log.push("tryFin:" + tryFin());
            function finInside() {
                with ({ x: 4 }) {
                    try { return "ret"; }
                    finally { log.push("finInside:" + x); }
                }
            }
            log.push("finIn:" + finInside());
            function tryCatch() {
                try {
                    with ({ x: 1 }) { throw "boom"; }
                } catch (e) {
                    log.push("catchOutside:" + typeof x + ":" + e);
                }
            }
            tryCatch();
            function switchWith() {
                var out = [];
                with ({ k: 2 }) {
                    switch (k) {
                        case 1: out.push("one"); break;
                        case 2: out.push("two"); break;
                        default: out.push("def");
                    }
                }
                return out.join(",");
            }
            log.push(switchWith());
            function loops() {
                var out = [];
                for (var i = 0; i < 3; i++) {
                    with ({ v: i }) {
                        if (v === 1) continue;
                        out.push(v);
                    }
                }
                return out.join(",");
            }
            log.push(loops());
            function labelled() {
                var out = [];
                outer: with ({ v: 1 }) {
                    out.push(v);
                    break outer;
                    out.push("bad");
                }
                out.push("after");
                return out.join(",");
            }
            log.push(labelled());
            function nestedFinally() {
                var out = [];
                try {
                    try {
                        with ({ x: 1 }) {
                            try { throw "e"; }
                            finally { out.push("inner:" + x); }
                        }
                    } catch (e) {
                        out.push("caught:" + e);
                    }
                } finally {
                    out.push("outer:" + typeof x);
                }
                return out.join(",");
            }
            log.push(nestedFinally());
            log.join("|");
            "#,
        );
        assert_eq!(
            out,
            "finOutside:undefined|tryFin:1|finInside:4|finIn:ret|catchOutside:undefined:boom|two|0,2|1,after|inner:1,caught:e,outer:undefined",
            "stress_gc={stress_gc}"
        );
    }
}

#[test]
fn with_async_and_generator_suspension() {
    for stress_gc in [false, true] {
        let mut rt = make_rt(stress_gc);
        let realm = rt.default_realm();
        let out = run_async_script(
            &mut rt,
            realm,
            r#"
            globalThis.__out = [];
            async function af() {
                var o = { v: 10 };
                with (o) {
                    await Promise.resolve();
                    __out.push("await:" + v);
                    v = 11;
                    __out.push("after:" + v);
                }
                __out.push("outside:" + o.v);
            }
            async function* ag() {
                with ({ q: 7 }) {
                    yield q;
                    await Promise.resolve();
                    q = 8;
                    yield q;
                }
            }
            (async () => {
                await af();
                var it = ag();
                var r1 = await it.next();
                var r2 = await it.next();
                __out.push("ag:" + r1.value + ":" + r2.value);
            })();
            "#,
        );
        assert_eq!(
            out, "await:10|after:11|outside:11|ag:7:8",
            "stress_gc={stress_gc}"
        );
    }
}

#[test]
fn with_primitive_conversion_and_nullish_errors() {
    for stress_gc in [false, true] {
        let mut rt = make_rt(stress_gc);
        let realm = rt.default_realm();
        let out = eval_string(
            &mut rt,
            realm,
            r#"
            var log = [];
            with ("abc") {
                log.push(length, charAt(1), toUpperCase());
            }
            with (1) { log.push("num"); }
            with (true) { log.push("bool"); }
            with (10n) { log.push("big"); }
            with (Symbol("s")) { log.push("sym"); }
            try {
                with (null) {}
                log.push("null-no");
            } catch (e) {
                log.push("null:" + e.name);
            }
            try {
                with (undefined) {}
                log.push("undef-no");
            } catch (e) {
                log.push("undef:" + e.name);
            }
            log.join("|");
            "#,
        );
        assert_eq!(
            out, "3|b|ABC|num|bool|big|sym|null:TypeError|undef:TypeError",
            "stress_gc={stress_gc}"
        );
    }
}

#[test]
fn with_strict_mode_and_invalid_body_early_errors() {
    let mut rt = make_rt(false);
    let realm = rt.default_realm();
    for src in [
        "\"use strict\"; with ({}) {}",
        "function f() { \"use strict\"; with ({}) {} }",
        "class C { m() { with ({}) {} } }",
        "class C { static { with ({}) {} } }",
        "with ({}) function f() {}",
        "with ({}) async function f() {}",
        "with ({}) function* g() {}",
        "with ({}) label1: label2: function f() {}",
        "with ({}) let x = 1;",
        "with ({}) const x = 1;",
        "with ({}) class C {}",
        "\"use strict\"; with ({}) label: function f() {}",
    ] {
        assert_syntax_error(&mut rt, realm, src);
    }
    let out = eval_string(
        &mut rt,
        realm,
        r#"
        var out = [];
        with ({}) {
            lbl: {
                out.push("body");
                break lbl;
                out.push("bad");
            }
        }
        out.join("|");
        "#,
    );
    assert_eq!(out, "body");
}
