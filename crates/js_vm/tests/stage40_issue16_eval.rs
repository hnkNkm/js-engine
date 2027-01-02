use js_vm::{BufferHostHooks, RealmId, Runtime};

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

#[test]
fn issue16_direct_eval_block_let_const_and_assignment() {
    for stress_gc in [false, true] {
        let mut rt = make_rt(stress_gc);
        let realm = rt.default_realm();
        let src = r#"
            const out = [];
            {
                let x = 10;
                const y = 20;
                out.push(eval("x + 5"));
                out.push(eval("x + y"));
                eval("x = 15");
                out.push(x);
                let err = "none";
                try { eval("y = 1"); } catch (e) { err = e.name; }
                out.push(err, y);
            }
            out.push(typeof x);
            let gx = 7;
            const gy = 8;
            out.push(eval("gx + gy"));
            eval("gx = 9");
            out.push(gx);
            let gerr = "none";
            try { eval("gy = 1"); } catch (e) { gerr = e.name; }
            out.push(gerr, gy);
            out.join(",");
        "#;
        assert_eq!(
            eval_string(&mut rt, realm, src),
            "15,30,15,TypeError,20,undefined,15,9,TypeError,8",
            "stress_gc={stress_gc}"
        );
    }
}

#[test]
fn issue16_direct_eval_params_nested_scopes_arguments_this() {
    let mut rt = make_rt(false);
    let realm = rt.default_realm();
    let src = r#"
        function outer(a, b) {
            let c = 3;
            function inner(d) {
                let e = 5;
                return eval("a + b + c + d + e");
            }
            return inner(4);
        }
        function argsFn(a) {
            return eval("arguments[0] + arguments.length");
        }
        function outerArgs() {
            const arrow = () => eval("arguments[0] * 2");
            return arrow();
        }
        function outerUpdate() {
            let x = 1;
            function inner() { eval("x = 8"); }
            inner();
            return x;
        }
        function nestedOuter() {
            let oy = 7;
            function inner() { return eval("oy * 2"); }
            return inner();
        }
        const obj = { v: 7, m() { return eval("this.v"); } };
        [
            outer(1, 2),
            argsFn(10),
            outerArgs(6),
            obj.m(),
            outerUpdate(),
            nestedOuter(),
        ].join(",");
    "#;
    assert_eq!(eval_string(&mut rt, realm, src), "15,11,12,7,8,14");
}

#[test]
fn issue16_direct_eval_closures_and_block_scope() {
    for stress_gc in [false, true] {
        let mut rt = make_rt(stress_gc);
        let realm = rt.default_realm();
        let src = r#"
            function make(a) {
                let x = 10;
                let g = eval("() => a + x");
                let before = g();
                x = 20;
                let afterX = g();
                a = 5;
                let afterA = g();
                return [before, afterX, afterA, g()].join(":");
            }
            function blockClosure() {
                let fn;
                { let x = 7; fn = eval("() => x"); }
                let y = 99;
                return fn();
            }
            function blockUpdateClosure() {
                let fn;
                { let x = 1; fn = eval("() => { x += 10; return x; }"); }
                let z = 100;
                return [fn(), fn()].join(",");
            }
            function innerClosure() {
                let x = 1;
                function f() {
                    let y = 2;
                    return eval("() => x + y");
                }
                let g = f();
                x = 10;
                return g();
            }
            [
                make(1),
                blockClosure(),
                blockUpdateClosure(),
                innerClosure(),
            ].join("|");
        "#;
        assert_eq!(
            eval_string(&mut rt, realm, src),
            "11:21:25:25|7|11,21|12",
            "stress_gc={stress_gc}"
        );
    }
}

#[test]
fn issue16_direct_eval_typeof_tdz_and_errors() {
    let mut rt = make_rt(false);
    let realm = rt.default_realm();
    let src = r#"
        function run() {
            const out = [];
            {
                let err = "none";
                try { eval("typeof later"); } catch (e) { err = e.name; }
                out.push(err);
                let later = 1;
            }
            {
                let x = 3;
                out.push(eval("typeof x"), eval("typeof notDefined"), eval("typeof globalThis"));
            }
            let err2 = "none";
            try { eval("let ="); } catch (e) { err2 = e.name; }
            out.push(err2);
            out.push(String(eval()), String(eval(5)), String(eval("undefined")));
            return out.join(",");
        }
        run();
    "#;
    assert_eq!(
        eval_string(&mut rt, realm, src),
        "ReferenceError,number,undefined,object,SyntaxError,undefined,5,undefined"
    );
}

#[test]
fn issue16_direct_eval_with_environment_and_callable_this() {
    let mut rt = make_rt(false);
    let realm = rt.default_realm();
    let src = r#"
        const log = [];
        let outer = 1;
        with ({ wx: 42, outer: 2 }) {
            log.push(eval("wx"));
            log.push(eval("outer"));
            eval("outer = 5");
            log.push(outer);
        }
        log.push(outer);
        with ({}) {
            let inw = 5;
            log.push(eval("inw"));
        }
        with ({ tag: "T", m() { return this.tag; } }) {
            log.push(eval("m()"));
        }
        function callEnv() {
            function sloppy() { return this === globalThis ? "global" : "other"; }
            function strict() { "use strict"; return this === undefined ? "undef" : "other"; }
            let f = sloppy;
            let s = strict;
            return eval("f()") + "," + eval("s()");
        }
        log.push(callEnv());
        function withClosure() {
            let g;
            with ({ cx: 44 }) { g = eval("() => cx"); }
            return g();
        }
        log.push(withClosure());
        let seenThis = null;
        with ({ eval(s) { seenThis = this; return "custom:" + s; } }) {
            log.push(eval("abc"));
        }
        log.push(seenThis && seenThis.eval ? "this-ok" : "bad");
        log.join("|");
    "#;
    assert_eq!(
        eval_string(&mut rt, realm, src),
        "42|2|5|1|5|T|global,undef|44|custom:abc|this-ok"
    );
}

#[test]
fn issue16_indirect_eval_still_global() {
    let mut rt = make_rt(false);
    let realm = rt.default_realm();
    let src = r#"
        var globalVar = 100;
        let globalLet = 200;
        function indirect() {
            let globalVar = 1;
            let globalLet = 2;
            const out = [];
            out.push((0, eval)("typeof globalVar === 'undefined' ? -1 : globalVar"));
            out.push((0, eval)("globalLet"));
            out.push(evalCall());
            out.push(eval?.("globalVar"));
            let e = eval;
            out.push(e("globalVar"));
            function shadow() {
                let eval = (s) => "shadow:" + s;
                return eval("x");
            }
            out.push(shadow());
            return out.join(",");
        }
        function evalCall() {
            return eval.call(null, "globalVar + globalLet");
        }
        indirect();
    "#;
    assert_eq!(
        eval_string(&mut rt, realm, src),
        "100,200,300,100,100,shadow:x"
    );
}

#[test]
fn issue16_direct_eval_strict_mode_semantics() {
    let mut rt = make_rt(false);
    let realm = rt.default_realm();
    let src = r#"
        function strictCaller() {
            "use strict";
            let x = 10;
            const out = [];
            out.push(eval("x + 1"));
            out.push(String(eval("this")));
            let err = "none";
            try { eval("undeclaredStrict = 1"); } catch (e) { err = e.name; }
            out.push(err, typeof undeclaredStrict);
            let r = eval("'use strict'; var sv = 4; sv");
            out.push(r, typeof sv);
            return out.join(",");
        }
        function sloppyCaller() {
            let x = 5;
            const out = [];
            out.push(eval("x + 1"));
            let r = eval("'use strict'; var sv2 = 6; sv2");
            out.push(r, typeof sv2);
            return out.join(",");
        }
        strictCaller() + "|" + sloppyCaller();
    "#;
    assert_eq!(
        eval_string(&mut rt, realm, src),
        "11,undefined,ReferenceError,undefined,4,undefined|6,6,undefined"
    );
}

#[test]
fn issue16_direct_eval_returning_functions_and_nested_eval() {
    let mut rt = make_rt(false);
    let realm = rt.default_realm();
    let src = r#"
        function makeAdder(base) {
            let bonus = 2;
            let fn = eval("(function (x) { return base + bonus + x; })");
            bonus = 5;
            return fn;
        }
        function nested() {
            let n = 1;
            let fn = eval("let m = 2; eval(\"(x) => n + m + x\")");
            n = 10;
            return fn(3);
        }
        function nestedUpdate() {
            let n = 1;
            let f = eval("eval(\"() => { n += 5; return n; }\")");
            return [f(), f(), n].join(",");
        }
        function evalFuncDecl() {
            let x = 5;
            return eval("function g(y) { return x + y; } g(7)");
        }
        const add = makeAdder(10);
        [add(1), nested(), nestedUpdate(), evalFuncDecl()].join("|");
    "#;
    assert_eq!(eval_string(&mut rt, realm, src), "16|15|6,11,11|12");
}

#[test]
fn issue16_direct_eval_spill_path_and_wide_slots() {
    let mut rt = make_rt(false);
    let realm = rt.default_realm();
    let src = r#"
        function f4(a, b, c, d) { return [a, b, c, d].join(":"); }
        function nestedEval() {
            let nv = 9;
            return f4(eval("nv + 1"), 2, 3, 4);
        }
        function spreadEval() {
            let sv = 8;
            return f4(eval(...["sv + 1"]), 2, 3, 4);
        }
        function pick(a, b, c, d) { return a; }
        function closureFromNested() {
            let cx = 10;
            let fn = pick(eval("() => cx"), 1, 2, 3);
            return fn();
        }
        [nestedEval(), spreadEval(), closureFromNested()].join("|");
    "#;
    assert_eq!(eval_string(&mut rt, realm, src), "10:2:3:4|9:2:3:4|10");

    let mut wide = String::from("function wide() {\n");
    for i in 0..180 {
        wide.push_str(&format!("let v{i} = {i};\n"));
    }
    wide.push_str("return eval(\"v0 + v90 + v179\");\n}\nwide();");
    assert_eq!(eval_string(&mut rt, realm, &wide), "269");
}

#[test]
fn issue16_direct_eval_exceptions_generators_async_and_shadow_tdz() {
    let mut rt = make_rt(false);
    let realm = rt.default_realm();
    let src = r#"
        function caught() {
            try {
                eval("throw new RangeError('boom')");
                return "none";
            } catch (e) {
                return e.name + ":" + e.message;
            }
        }
        function returnSyntax() {
            try {
                eval("return 1;");
                return "none";
            } catch (e) {
                return e.name;
            }
        }
        function shadowTdz() {
            let x = 10;
            try {
                eval("typeof x; let x = 1;");
                return "none";
            } catch (e) {
                return e.name;
            }
        }
        function* gen(a) {
            let b = 2;
            yield eval("a + b");
            yield eval("() => a + b")();
        }
        let asyncResult = "pending";
        async function af(a) {
            let b = 2;
            return eval("a + b");
        }
        af(7).then((v) => { asyncResult = v; });
        const g = gen(5);
        [caught(), returnSyntax(), shadowTdz(), g.next().value, g.next().value, asyncResult].join("|");
    "#;
    let result = rt.eval_script(realm, src, false).unwrap();
    rt.drain_microtasks(realm).expect("drain microtasks");
    assert_eq!(
        rt.format_value(result),
        "RangeError:boom|SyntaxError|ReferenceError|7|7|pending"
    );
    assert_eq!(eval_string(&mut rt, realm, "asyncResult;"), "9");
}

#[test]
fn issue16_direct_eval_stress_gc() {
    for _ in 0..3 {
        let mut rt = make_rt(true);
        let realm = rt.default_realm();
        let src = r#"
            function run() {
                let total = 0;
                for (let i = 0; i < 30; i++) {
                    let x = i;
                    let get = eval("() => x * 2");
                    let set = eval("(v) => { x = v; }");
                    set(i + 1);
                    total += get();
                    let inner = eval("let y = i; (() => x + y)");
                    total += inner();
                }
                return total;
            }
            run();
        "#;
        assert_eq!(eval_string(&mut rt, realm, src), "1830");
    }
}
