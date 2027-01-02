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

fn run_async_script_sorted(rt: &mut Runtime, realm: RealmId, src: &str) -> String {
    eval_value(rt, realm, src);
    rt.drain_microtasks(realm)
        .unwrap_or_else(|e| panic!("drain failed: {}", rt.format_error(&e)));
    eval_string(rt, realm, "globalThis.__out.slice().sort().join('|')")
}

#[test]
fn addition_coercion_and_primitive_wrappers() {
    for stress_gc in [false, true] {
        let mut rt = make_rt(stress_gc);
        let realm = rt.default_realm();
        let out = eval_string(
            &mut rt,
            realm,
            r#"
            function f() {}
            const symbolErr = (fn) => { try { fn(); return "no"; } catch (e) { return e.name; } };
            const nativeFn = Math.abs;
            [
                typeof (f + 1) === "string" && (f + 1).startsWith("function"),
                [] + 1,
                typeof ({} + function () {}),
                (1n + "x"),
                ("1" + 1n),
                symbolErr(() => "x" + Symbol()),
                symbolErr(() => Symbol() + "x"),
                symbolErr(() => 1 + Symbol()),
                symbolErr(() => 1 + 1n),
                Number.isNaN(+nativeFn),
                typeof (nativeFn + "") === "string",
                Object(12345).valueOf(),
                Object.prototype.toString.call(Object(12345)),
                Object(true).valueOf(),
                Object(10n).valueOf(),
                Object("x").valueOf(),
                Object("x") instanceof String,
                new Object(5) instanceof Number,
            ].join("|");
            "#,
        );
        assert_eq!(
            out,
            "true|1|string|1x|11|TypeError|TypeError|TypeError|TypeError|true|true|12345|[object Number]|true|10|x|true|true",
            "stress_gc={stress_gc}"
        );
    }
}

#[test]
fn class_static_block_await_binding_early_errors() {
    let mut rt = make_rt(false);
    let realm = rt.default_realm();
    assert_syntax_error(&mut rt, realm, "class C { static { let await = 1; } }");
    assert_syntax_error(&mut rt, realm, "class C { static { var await = 1; } }");
    let out = eval_string(
        &mut rt,
        realm,
        r#"
        class C {
            static {
                this.v = (function (await) { return await; })(7);
                this.w = ((await) => await)(8);
                this.a = (async () => 1)();
            }
        }
        [C.v, C.w, typeof C.a.then].join(":");
        "#,
    );
    assert_eq!(out, "7:8:function");
}

#[test]
fn promise_combinator_descriptors_and_element_guards() {
    for stress_gc in [false, true] {
        let mut rt = make_rt(stress_gc);
        let realm = rt.default_realm();
        let out = eval_string(
            &mut rt,
            realm,
            r#"
            const desc = (fn) => {
                const name = Object.getOwnPropertyDescriptor(fn, "name");
                const length = Object.getOwnPropertyDescriptor(fn, "length");
                return [name.configurable, name.writable, name.enumerable,
                        length.configurable, length.writable, length.enumerable].join("");
            };
            const methods = [Promise.all, Promise.allSettled, Promise.any, Promise.race,
                             Promise.resolve, Promise.reject, Promise.withResolvers];
            [
                methods.map((fn) => fn.name + ":" + fn.length + ":" + desc(fn)).join(","),
                (() => {
                    const fn = function named(a, b) {};
                    delete fn.name;
                    delete fn.length;
                    return [fn.hasOwnProperty("name"), fn.hasOwnProperty("length"),
                            fn.name, fn.length, Object.keys(fn).length].join(":");
                })(),
                (() => {
                    const fn = Promise.all;
                    Object.defineProperty(fn, "name", { value: "renamed" });
                    Object.defineProperty(fn, "length", { value: 3 });
                    return [fn.name, fn.length].join(":");
                })(),
            ].join("|");
            "#,
        );
        let expected = [
            "all:1:truefalsefalsetruefalsefalse,allSettled:1:truefalsefalsetruefalsefalse,any:1:truefalsefalsetruefalsefalse,race:1:truefalsefalsetruefalsefalse,resolve:1:truefalsefalsetruefalsefalse,reject:1:truefalsefalsetruefalsefalse,withResolvers:0:truefalsefalsetruefalsefalse",
            "false:false:::0",
            "renamed:3",
        ]
        .join("|");
        assert_eq!(out, expected, "stress_gc={stress_gc}");
    }
}

#[test]
fn promise_combinators_guard_and_capability_rejection() {
    let mut rt = make_rt(false);
    let realm = rt.default_realm();
    let out = run_async_script_sorted(
        &mut rt,
        realm,
        r#"
        globalThis.__out = [];
        let captured;
        const thenable = {
            then(resolveElement) {
                captured = resolveElement;
                resolveElement(1);
                resolveElement(2);
            }
        };
        Promise.all([thenable]).then((values) => {
            __out.push("all:" + values.join(",") + ":" + captured.length + ":" + captured.name);
        });
        const thrown = new Error("resolve boom");
        const P = function (executor) {
            return new Promise(function (_, reject) {
                executor(function () { throw thrown; }, reject);
            });
        };
        P.resolve = Promise.resolve;
        Promise.all.call(P, []).then(
            () => __out.push("cap:fulfilled"),
            (reason) => __out.push("cap:" + (reason === thrown))
        );
        "#,
    );
    assert_eq!(out, "all:1:1:|cap:true");
}

#[test]
fn async_generator_early_errors_and_valid_super_forms() {
    let mut rt = make_rt(false);
    let realm = rt.default_realm();
    for src in [
        "async function* g() { super(); }",
        "async function* g() { super.x; }",
        "async function* g(a = await 1) {}",
        "async function* g(a = yield 1) {}",
        "async function* g(a = super()) {}",
        "async function* g(a = super.x) {}",
        "async function* g() { yield\n* 1; }",
        "async function* g(...a,) {}",
        "async function* g() { void yield; }",
        "async function* g() { yield; }",
    ] {
        if src == "async function* g() { yield; }" {
            assert!(rt.eval_script(realm, src, false).is_ok());
        } else {
            assert_syntax_error(&mut rt, realm, src);
        }
    }
    let out = eval_string(
        &mut rt,
        realm,
        r#"
        class A { m() { return 1; } }
        class B extends A {
            constructor() { super(); this.x = 2; }
            m() { return super.m() + 1; }
        }
        const b = new B();
        [b.x, b.m(), (function (f) { return typeof f; })(async function* g() {})].join(":");
        "#,
    );
    assert_eq!(out, "2:2:function");
}

#[test]
fn named_function_expression_self_binding_and_arguments() {
    for stress_gc in [false, true] {
        let mut rt = make_rt(stress_gc);
        let realm = rt.default_realm();
        let out = eval_string(
            &mut rt,
            realm,
            r#"
            let sloppy = function BindingIdentifier() {
                BindingIdentifier = 1;
                return BindingIdentifier;
            };
            let sloppyArrow = function BindingIdentifier() {
                (() => { BindingIdentifier = 1; })();
                return BindingIdentifier;
            };
            let strict = function BindingIdentifier() {
                "use strict";
                try {
                    BindingIdentifier = 1;
                    return "no-throw";
                } catch (e) {
                    return e.name;
                }
            };
            let shadowParam = function name(name) { return name; };
            let shadowVar = function name() { var name = 5; return name; };
            let closure = function name() { return () => name; };
            function argsAssign() { arguments = 9; return arguments; }
            function argsArrow() {
                (() => { arguments = 7; })();
                return arguments;
            }
            function argsVar() { var arguments = 4; return arguments; }
            function argsLet() { let arguments = 3; return arguments; }
            [
                sloppy() === sloppy,
                sloppyArrow() === sloppyArrow,
                strict(),
                shadowParam(6),
                shadowVar(),
                closure()() === closure,
                argsAssign(1),
                argsArrow(2),
                argsVar(),
                argsLet(),
            ].join("|");
            "#,
        );
        assert_eq!(
            out, "true|true|TypeError|6|5|true|9|7|4|3",
            "stress_gc={stress_gc}"
        );
    }
}

#[test]
fn for_await_destructuring_in_and_sloppy_arguments_eval() {
    let mut rt = make_rt(false);
    let realm = rt.default_realm();
    let out = run_async_script(
        &mut rt,
        realm,
        r#"
        globalThis.__out = [];
        let eval;
        async function fn() {
            for await ([arguments = 4, eval = 5] of [[]]) {
                __out.push("args:" + arguments + ":" + eval);
            }
            for await ([x = "x" in { x: 1 }] of [[]]) {
                __out.push("in-array:" + x);
            }
            for await ({ y = "y" in { y: 1 } } of [{}]) {
                __out.push("in-object:" + y);
            }
        }
        fn().then(() => __out.push("done"), (e) => __out.push("err:" + e.message));
        "#,
    );
    assert_eq!(out, "args:4:5|in-array:true|in-object:true|done");
}

#[test]
fn for_await_promise_resolve_constructor_and_return_close() {
    let mut rt = make_rt(false);
    let realm = rt.default_realm();
    let out = run_async_script(
        &mut rt,
        realm,
        r#"
        globalThis.__out = [];
        (async () => {
            const p = Promise.resolve(10);
            let lookups = 0;
            Object.defineProperty(p, "constructor", {
                get() { lookups++; return Promise; },
                configurable: true,
            });
            const awaited = await p;
            __out.push("await:" + awaited + ":" + lookups);

            const bad = Promise.resolve(0);
            Object.defineProperty(bad, "constructor", {
                get() { throw new Error("constructor boom"); },
                configurable: true,
            });
            async function consumes() {
                for await (const value of [bad]) {
                    __out.push("unreachable:" + value);
                }
            }
            try {
                await consumes();
                __out.push("bad:fulfilled");
            } catch (e) {
                __out.push("bad:" + e.message);
            }

            let unreachable = 0;
            let nextCount = 0;
            let returnCount = 0;
            const iterator = {
                next() { nextCount++; return { done: false, value: undefined }; },
                return() { returnCount++; return null; },
            };
            const iterable = { [Symbol.iterator]() { return iterator; } };
            async function* gen() {
                for await ([{} = yield] of [iterable]) {
                    unreachable++;
                }
            }
            const genIter = gen();
            const first = await genIter.next();
            __out.push("next:" + first.done + ":" + first.value);
            try {
                await genIter.return();
                __out.push("return:fulfilled");
            } catch (e) {
                __out.push("return:" + e.constructor.name);
            }
            __out.push("counts:" + nextCount + ":" + returnCount + ":" + unreachable);
        })();
        "#,
    );
    assert_eq!(
        out,
        "await:10:1|bad:constructor boom|next:false:undefined|return:TypeError|counts:1:1:0"
    );
}

#[test]
fn async_generator_yield_thenable_resolving_function_metadata() {
    let mut rt = make_rt(false);
    let realm = rt.default_realm();
    let out = run_async_script(
        &mut rt,
        realm,
        r#"
        globalThis.__out = [];
        let captured;
        const thenable = {
            then(resolve) {
                captured = resolve;
                resolve(resolve);
            },
        };
        async function* gen() {
            yield thenable;
        }
        gen().next().then((result) => {
            let constructable = true;
            try { Reflect.construct(captured, []); } catch (e) { constructable = !(e instanceof TypeError); }
            __out.push("value:" + (result.value === captured));
            __out.push("meta:" + captured.length + ":" + captured.name + ":" + constructable);
        });
        "#,
    );
    assert_eq!(out, "value:true|meta:1::false");
}
