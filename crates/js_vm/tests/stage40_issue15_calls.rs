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

fn nested_calls(depth: usize) -> String {
    let mut expr = String::from("x");
    for _ in 0..depth {
        expr = format!("f({expr}, 1, 2, 3)");
    }
    format!(
        "(() => {{ function f(a, b, c, d) {{ return a + b + c + d; }} let x = 1; return {expr}; }})();"
    )
}

fn method_chain(depth: usize) -> String {
    let mut chain = String::from("x");
    for _ in 0..depth {
        chain.push_str(".put(1, 2)");
    }
    format!(
        "(() => {{ let x = {{ count: 0, put(a, b) {{ this.count += a + b; return this; }} }}; let r = {chain}; return [r === x, x.count].join(\",\"); }})();"
    )
}

#[test]
fn issue15_deep_nested_calls_100_and_120() {
    for stress_gc in [false, true] {
        let mut rt = make_rt(stress_gc);
        let realm = rt.default_realm();
        for depth in [100usize, 120] {
            let src = nested_calls(depth);
            let expected = 1 + 6 * depth;
            assert_eq!(
                eval_string(&mut rt, realm, &src),
                expected.to_string(),
                "nested depth {depth} stress_gc={stress_gc}"
            );
        }
    }
}

#[test]
fn issue15_deep_method_chains_150_and_180() {
    for stress_gc in [false, true] {
        let mut rt = make_rt(stress_gc);
        let realm = rt.default_realm();
        for depth in [150usize, 180] {
            let src = method_chain(depth);
            let expected = format!("true,{}", 3 * depth);
            assert_eq!(
                eval_string(&mut rt, realm, &src),
                expected,
                "chain depth {depth} stress_gc={stress_gc}"
            );
        }
    }
}

#[test]
fn issue15_deep_chains_preserve_receiver_and_side_effects() {
    let mut rt = make_rt(false);
    let realm = rt.default_realm();
    let src = r#"
        const log = [];
        function mark(tag, value) { log.push(tag); return value; }
        const obj = {
            v: 7,
            put(a, b) { log.push("put:" + (this === obj) + ":" + a + ":" + b); return this; }
        };
        function wrap(x) { return x; }
        const r = wrap(obj.put(mark("a1", 1), mark("a2", 2)).put(mark("b1", 3), mark("b2", 4)));
        [r === obj, obj.v, log.join(",")].join("|");
    "#;
    assert_eq!(
        eval_string(&mut rt, realm, src),
        "true|7|a1,a2,put:true:1:2,b1,b2,put:true:3:4"
    );
}

#[test]
fn issue15_evaluation_order_methods_optional_and_spread() {
    for stress_gc in [false, true] {
        let mut rt = make_rt(stress_gc);
        let realm = rt.default_realm();
        let src = r#"
            const log = [];
            function f(a, b, c, d) { log.push("f:" + a + ":" + b + ":" + c + ":" + d); return a; }
            function g(x) { log.push("g:" + x); return x + 1; }
            function h(x) { log.push("h:" + x); return x + 2; }
            function key(x) { log.push(x); return x; }
            const out = [];

            out.push(f(g(1), h(2), 3, 4));
            out.push(log.join(","));

            log.length = 0;
            const obj = {
                _v: 10,
                get m() {
                    log.push("getm");
                    return function (a, b) {
                        log.push("callm:" + this._v + ":" + a + ":" + b);
                        return this._v + a + b;
                    };
                }
            };
            out.push(obj.m(g(5), h(6)));
            out.push(log.join(","));

            log.length = 0;
            out.push(f(...[g(7), h(8), 9, 10]));
            out.push(log.join(","));

            log.length = 0;
            out.push(obj.m(...[g(11), h(12)]));
            out.push(log.join(","));

            log.length = 0;
            const callable = { a: function (x) { log.push("call:" + x); return this === callable; } };
            out.push(String(null?.m(g(100))), String(obj.missing?.(g(101))), String(callable?.a(g(102))));
            out.push(log.join(","));

            log.length = 0;
            out.push(String(null?.[g(200)]), String(callable["nope"]?.(g(201))));
            out.push(String(null?.[key("k")](g(202))), String(callable?.[key("a")](g(204))));
            out.push(log.join(","));

            out.join("|");
        "#;
        assert_eq!(
            eval_string(&mut rt, realm, src),
            "2|g:1,h:2,f:2:4:3:4|24|getm,g:5,h:6,callm:10:6:8|8|g:7,h:8,f:8:10:9:10|36|getm,g:11,h:12,callm:10:12:14|undefined|undefined|true|g:102,call:103|undefined|undefined|undefined|true|a,g:204,call:205".to_string(),
            "stress_gc={stress_gc}"
        );
    }
}

#[test]
fn issue15_new_and_exception_semantics() {
    for stress_gc in [false, true] {
        let mut rt = make_rt(stress_gc);
        let realm = rt.default_realm();
        let src = r#"
            const log = [];
            function C(a, b) {
                log.push("C:" + (new.target === C) + ":" + a + ":" + b);
                this.a = a;
                this.b = b;
            }
            const c = new C(new C(1, 2), 3);
            const spread = new C(...[4, 5]);
            let thrown = "none";
            function boom() { log.push("boom"); throw new TypeError("inner"); }
            function f(a, b) { return a + b; }
            try {
                f(boom(), f(1, 2));
            } catch (e) {
                thrown = e.name + ":" + e.message;
            }
            [c.a.a, c.a.b, c.b, spread.a, spread.b, thrown, log.join(",")].join("|");
        "#;
        assert_eq!(
            eval_string(&mut rt, realm, src),
            "1|2|3|4|5|TypeError:inner|C:true:1:2,C:true:[object Object]:3,C:true:4:5,boom"
                .to_string(),
            "stress_gc={stress_gc}"
        );
    }
}

#[test]
fn issue15_with_callable_nested_call_preserves_this() {
    let mut rt = make_rt(false);
    let realm = rt.default_realm();
    let src = r#"
        function f(a, b, c, d) { return a + ":" + b + ":" + c + ":" + d; }
        let out;
        with ({ m(x) { return "this:" + (this && this.tag) + ":" + x; }, tag: "obj" }) {
            out = f(m(9), 1, 2, 3);
        }
        out;
    "#;
    assert_eq!(eval_string(&mut rt, realm, src), "this:obj:9:1:2:3");
}

#[test]
fn issue15_closures_async_generators_and_arguments() {
    let mut rt = make_rt(false);
    let realm = rt.default_realm();
    let src = r#"
        function outer(a) {
            let b = 2;
            function inner(c) {
                return function (d) {
                    return f(a, b, c, d);
                };
            }
            return inner(3);
        }
        function f(a, b, c, d) { return a + b + c + d; }
        const closure = outer(1);
        function useArgs(x) {
            return f(arguments[0], arguments[1], x, 4);
        }
        const out = [closure(4), useArgs(5, 6), f(f(1, 2, 3, 4), 5, 6, 7)];

        function* gen() {
            yield f(f(1, 2, 3, 4), 5, 6, 7);
            yield closure(10);
        }
        const g = gen();
        out.push(g.next().value, g.next().value);

        let asyncResult = "pending";
        async function af() {
            return f(f(10, 20, 30, 40), 1, 2, 3);
        }
        af().then((v) => { asyncResult = v; });
        out.push(asyncResult);
        out.join(",");
    "#;
    let result = rt.eval_script(realm, src, false).unwrap();
    rt.drain_microtasks(realm).expect("drain microtasks");
    assert_eq!(rt.format_value(result), "10,20,28,28,16,pending");
    assert_eq!(eval_string(&mut rt, realm, "asyncResult;"), "106");
}

#[test]
fn issue15_stress_gc_preserves_spilled_object_args() {
    for _ in 0..2 {
        let mut rt = make_rt(true);
        let realm = rt.default_realm();
        let src = r#"
            function pick(a, b, c, d) {
                return a.v + b.v + c.v + d.v;
            }
            function make(v) { return { v: v, pad: [v, v + 1, v + 2] }; }
            let sum = 0;
            for (let i = 0; i < 20; i++) {
                sum += pick(make(i), make(i + 1), make(i + 2), make(i + 3));
            }
            sum;
        "#;
        assert_eq!(eval_string(&mut rt, realm, src), "880");
    }
}
