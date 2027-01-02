use js_vm::{BufferHostHooks, RealmId, Runtime, VmError};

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

fn run_async_out(rt: &mut Runtime, realm: RealmId, body: &str) -> String {
    let wrapped = format!(
        "globalThis.__out = 'pending';\n(async () => {{\n{body}\n}})().catch((e) => {{\n  globalThis.__out = 'REJECTED:' + (e && e.message ? e.message : String(e));\n}});"
    );
    if let Err(e) = rt.eval_script(realm, &wrapped, false) {
        panic!("eval failed: {} for body:\n{body}", rt.format_error(&e));
    }
    rt.drain_microtasks(realm)
        .unwrap_or_else(|e| panic!("drain failed: {}", rt.format_error(&e)));
    eval_string(rt, realm, "globalThis.__out")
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

#[test]
fn for_await_destructuring_binding_and_assignment_patterns() {
    let mut rt = make_rt(false);
    let realm = rt.default_realm();
    let out = run_async_out(
        &mut rt,
        realm,
        r#"
        const out = [];
        async function collect() {
            for await (const [a, b = 2, ...rest] of [[1, undefined, 3, 4]]) {
                out.push("array=" + a + ":" + b + ":" + rest.join(","));
            }
            for await (let { x, y: z = 5 } of [{ x: 10 }]) {
                out.push("object=" + x + ":" + z);
            }
            let p, q;
            for await ([p = 7, ...q] of [[]]) {
                out.push("assign-array=" + p + ":" + q.join(","));
            }
            let v;
            for await ({ v = 8 } of [{}]) {
                out.push("assign-object=" + v);
            }
            for await ({ "a-b": ab = 9 } of [{}]) {
                out.push("assign-default=" + ab);
            }
        }
        await collect();
        globalThis.__out = out.join("|");
        "#,
    );
    assert_eq!(
        out,
        "array=1:2:3,4|object=10:5|assign-array=7:|assign-object=8|assign-default=9"
    );
}

#[test]
fn switch_lexical_hoisting_and_single_statement_declaration_errors() {
    let mut rt = make_rt(false);
    let realm = rt.default_realm();
    let out = eval_string(
        &mut rt,
        realm,
        r#"
        const out = [];
        switch (1) {
            case 1:
                let x = 10;
                const y = 20;
                out.push(x + y);
                break;
            default:
                let z = 0;
        }
        let shadow = 1;
        switch (shadow) {
            case 1:
                let shadow = 2;
                out.push(shadow);
                break;
        }
        out.push(shadow);
        out.join("|");
        "#,
    );
    assert_eq!(out, "30|2|1");

    assert_syntax_error(&mut rt, realm, "for (;false;) let x = 1;");
    assert_syntax_error(&mut rt, realm, "if (true) const y = 1;");
    assert_syntax_error(&mut rt, realm, "while (false) class C {}");
    assert_eq!(eval_string(&mut rt, realm, "let x = 1; x"), "1");
}

#[test]
fn promise_combinators_reject_promptly_and_close_iterators() {
    let mut rt = make_rt(false);
    let realm = rt.default_realm();
    let out = run_async_out(
        &mut rt,
        realm,
        r#"
        const out = [];
        const origResolve = Promise.resolve;

        function makeInfiniteIterable(state) {
            return {
                [Symbol.iterator]() {
                    return {
                        next() {
                            state.nextCalls += 1;
                            return { value: null, done: false };
                        },
                        return() {
                            state.closeCalls += 1;
                            return {};
                        },
                    };
                },
            };
        }

        Promise.resolve = function () { throw new Error("resolve-boom"); };
        const pending = [];
        for (const name of ["all", "allSettled", "any", "race"]) {
            const state = { nextCalls: 0, closeCalls: 0 };
            pending.push(
                Promise[name](makeInfiniteIterable(state)).then(
                    () => out.push(name + ":fulfilled"),
                    (e) => out.push(name + ":" + e.message + ":" + state.nextCalls + ":" + state.closeCalls)
                )
            );
        }
        Promise.resolve = origResolve;
        await Promise.all(pending);

        const nextState = { calls: 0 };
        const nextErr = {
            [Symbol.iterator]() {
                return {
                    next() {
                        nextState.calls += 1;
                        throw new Error("next-boom");
                    },
                };
            },
        };
        await Promise.all(nextErr).then(
            () => out.push("next:fulfilled"),
            (e) => out.push("next:" + e.message + ":" + nextState.calls)
        );

        let thenClose = 0;
        const thenIter = {
            [Symbol.iterator]() {
                return {
                    next() { return { value: null, done: false }; },
                    return() { thenClose += 1; return {}; },
                };
            },
        };
        const p = new Promise(() => {});
        Object.defineProperty(p, "then", { value() { throw new Error("then-boom"); } });
        Promise.resolve = () => p;
        await Promise.all(thenIter).then(
            () => out.push("then:fulfilled"),
            (e) => out.push("then:" + e.message + ":" + thenClose)
        );
        Promise.resolve = origResolve;

        const all = await Promise.all([1, Promise.resolve(2), 3]);
        out.push("all=" + all.join(","));
        const settled = await Promise.allSettled([1, Promise.reject("e")]);
        out.push("settled=" + settled[0].status + ":" + settled[1].reason);
        const any = await Promise.any([Promise.reject("r"), Promise.resolve("ok")]);
        out.push("any=" + any);
        const race = await Promise.race([Promise.resolve("win"), new Promise(() => {})]);
        out.push("race=" + race);
        globalThis.__out = out.join("|");
        "#,
    );
    assert_eq!(
        out,
        "all:resolve-boom:1:1|allSettled:resolve-boom:1:1|any:resolve-boom:1:1|race:resolve-boom:1:1|next:next-boom:1|then:then-boom:1|all=1,2,3|settled=fulfilled:e|any=ok|race=win"
    );
}

#[test]
fn typed_array_shared_prototype_accessors_and_constructor_chain() {
    let mut rt = make_rt(false);
    let realm = rt.default_realm();
    let out = eval_string(
        &mut rt,
        realm,
        r#"
        const out = [];
        const TypedArray = Object.getPrototypeOf(Uint8Array);
        const shared = TypedArray.prototype;
        out.push("chain=" + (Object.getPrototypeOf(Uint8Array.prototype) === shared));
        out.push("ctor=" + (Uint8Array.prototype.constructor === Uint8Array));
        out.push("bpe=" + Uint8Array.prototype.BYTES_PER_ELEMENT + ":" + Uint8Array.BYTES_PER_ELEMENT);
        for (const name of ["length", "byteLength", "byteOffset", "buffer"]) {
            const d = Object.getOwnPropertyDescriptor(shared, name);
            out.push(name + "=" + (typeof d.get) + ":" + d.set + ":" + d.enumerable + ":" + d.configurable);
        }
        const tag = Object.getOwnPropertyDescriptor(shared, Symbol.toStringTag);
        out.push("tagdesc=" + (typeof tag.get) + ":" + tag.enumerable + ":" + tag.configurable);
        const ta = new Uint8Array([1, 2, 3, 4]).subarray(1, 3);
        out.push("values=" + ta.length + ":" + ta.byteLength + ":" + ta.byteOffset + ":" + (ta.buffer instanceof ArrayBuffer));
        out.push("own=" + Object.getOwnPropertyDescriptor(ta, "byteLength") + ":" + Object.getOwnPropertyDescriptor(ta, "length"));
        out.push("instanceof=" + (ta instanceof Uint8Array) + ":" + (ta instanceof TypedArray));
        out.push("string=" + Object.prototype.toString.call(ta));
        out.push("tag=" + ta[Symbol.toStringTag]);
        let threw = false;
        try { tag.get.call({}); } catch (e) { threw = e instanceof TypeError; }
        out.push("tag-invalid=" + threw);
        threw = false;
        try { Object.getOwnPropertyDescriptor(shared, "byteLength").get.call({}); } catch (e) { threw = e instanceof TypeError; }
        out.push("len-invalid=" + threw);
        const ab = new ArrayBuffer(8);
        const abd = Object.getOwnPropertyDescriptor(ArrayBuffer.prototype, "byteLength");
        out.push("ab=" + (typeof abd.get) + ":" + abd.set + ":" + ab.byteLength + ":" + Object.getOwnPropertyDescriptor(ab, "byteLength"));
        out.push("dv=" + new DataView(ab, 2, 4).byteLength);
        globalThis.__out = out.join("|");
        "#,
    );
    assert_eq_contains(&out);
}

fn assert_eq_contains(out: &str) {
    let expected = [
        "chain=true",
        "ctor=true",
        "bpe=1:1",
        "length=function:undefined:false:true",
        "byteLength=function:undefined:false:true",
        "byteOffset=function:undefined:false:true",
        "buffer=function:undefined:false:true",
        "tagdesc=function:false:true",
        "values=2:2:1:true",
        "own=undefined:undefined",
        "instanceof=true:true",
        "string=[object Uint8Array]",
        "tag=Uint8Array",
        "tag-invalid=false",
        "len-invalid=true",
        "ab=function:undefined:8:undefined",
        "dv=4",
    ];
    let parts: Vec<&str> = out.split('|').collect();
    assert_eq!(parts, expected);
}

#[test]
fn lexer_accepts_unicode_whitespace_and_line_terminators() {
    let mut rt = make_rt(false);
    let realm = rt.default_realm();
    let src = "\u{FEFF}var\u{00A0}x\u{3000}=\u{2003}1;\u{2028}var y = 2;\u{2029}var z = x + y;\nfunction f() { return\u{2028}7; }\nvar w = 1 // comment\u{2028}+ 2;\nz + \":\" + f() + \":\" + w;";
    let out = eval_string(&mut rt, realm, src);
    assert_eq!(out, "3:undefined:3");
}

#[test]
fn async_generator_function_has_own_prototype_object() {
    let mut rt = make_rt(false);
    let realm = rt.default_realm();
    let out = eval_string(
        &mut rt,
        realm,
        r#"
        const out = [];
        const ag = async function* () {};
        const sg = function* () {};
        const agProto = Object.getPrototypeOf(ag.prototype);
        const sgProto = Object.getPrototypeOf(sg.prototype);
        out.push("async=" + (agProto === Object.getPrototypeOf(ag())));
        out.push("sync=" + (sgProto === Object.getPrototypeOf(sg())));
        out.push("ctor=" + (ag.prototype.constructor === ag) + ":" + (sg.prototype.constructor === sg));
        const d = Object.getOwnPropertyDescriptor(ag, "prototype");
        out.push("desc=" + (typeof d.value) + ":" + d.writable + ":" + d.enumerable + ":" + d.configurable);
        out.push("has=" + ag.hasOwnProperty("prototype") + ":" + sg.hasOwnProperty("prototype"));
        ag.prototype = undefined;
        sg.prototype = null;
        out.push("fallback=" + (Object.getPrototypeOf(ag()) === agProto) + ":" + (Object.getPrototypeOf(sg()) === sgProto));
        globalThis.__out = out.join("|");
        "#,
    );
    assert_eq!(
        out,
        "async=true|sync=true|ctor=true:true|desc=object:true:false:false|has=true:true|fallback=true:true"
    );
}

#[test]
fn destructuring_iterator_close_nullish_and_named_function_properties() {
    let mut rt = make_rt(false);
    let realm = rt.default_realm();
    let out = eval_string(
        &mut rt,
        realm,
        r#"
        const out = [];
        let closeCalls = 0;
        const iter = {
            [Symbol.iterator]() {
                return {
                    next() { return { value: null, done: false }; },
                    return() { closeCalls += 1; return {}; },
                };
            },
        };
        let [x] = iter;
        out.push("normal-close=" + closeCalls);
        let abruptCalls = 0;
        const iter2 = {
            [Symbol.iterator]() {
                return {
                    next() { return { value: undefined, done: false }; },
                    return() { abruptCalls += 1; return {}; },
                };
            },
        };
        let caught = "";
        try { let [a = (() => { throw new Error("boom"); })()] = iter2; } catch (e) { caught = e.message; }
        out.push("abrupt=" + caught + ":" + abruptCalls);
        let nextCalls = 0;
        const iter3 = {
            [Symbol.iterator]() {
                return {
                    next() { nextCalls += 1; throw new Error("next"); },
                    return() { nextCalls += 100; return {}; },
                };
            },
        };
        try { let [b] = iter3; } catch (e) { out.push("next=" + e.message + ":" + nextCalls); }
        for (const value of [null, undefined]) {
            let threw = false;
            try { let {} = value; } catch (e) { threw = e instanceof TypeError; }
            out.push("nullish=" + threw);
        }
        let [...{ 0: v, length: len }] = [7, 8, 9];
        out.push("rest-obj=" + v + ":" + len);

        let arrow = () => {};
        let fn = function () {};
        let gen = function* () {};
        let cls = class {};
        let named = function original() {};
        out.push("names=" + arrow.name + ":" + fn.name + ":" + gen.name + ":" + cls.name + ":" + named.name);
        const nd = Object.getOwnPropertyDescriptor(arrow, "name");
        out.push("name-desc=" + nd.value + ":" + nd.writable + ":" + nd.enumerable + ":" + nd.configurable);
        arrow.name = "ignored";
        out.push("name-write=" + arrow.name);
        delete arrow.name;
        out.push("name-delete=" + arrow.name + ":" + arrow.hasOwnProperty("name"));
        Object.defineProperty(arrow, "name", nd);
        out.push("name-restore=" + arrow.name + ":" + arrow.hasOwnProperty("name"));
        const obj = { method: function () {}, arrow: () => {} };
        out.push("inferred=" + obj.method.name + ":" + obj.arrow.name);
        globalThis.__out = out.join("|");
        "#,
    );
    assert_eq!(
        out,
        "normal-close=1|abrupt=boom:1|next=next:1|nullish=true|nullish=true|rest-obj=7:3|names=arrow:fn:gen:cls:original|name-desc=arrow:false:false:true|name-write=arrow|name-delete=undefined:false|name-restore=arrow:true|inferred=method:arrow"
    );
}

#[test]
fn stage22_fixes_survive_stress_gc() {
    let mut rt = make_rt(true);
    let realm = rt.default_realm();
    let out = run_async_out(
        &mut rt,
        realm,
        r#"
        const out = [];
        async function f(it) {
            for await (const [a, b = 5] of it) out.push("fa=" + a + ":" + b);
        }
        await f([[1, undefined], [2, 3]]);
        let closeCalls = 0;
        const iter = {
            [Symbol.iterator]() {
                return {
                    next() { return { value: null, done: false }; },
                    return() { closeCalls += 1; return {}; },
                };
            },
        };
        const orig = Promise.resolve;
        Promise.resolve = function () { throw new Error("x"); };
        await Promise.all(iter).catch((e) => out.push("pa=" + e.message + ":" + closeCalls));
        Promise.resolve = orig;
        const ta = new Uint8Array([1, 2, 3]);
        out.push("ta=" + ta.byteLength + ":" + Object.prototype.toString.call(ta));
        const ag = async function* () {};
        out.push("ag=" + (Object.getPrototypeOf(ag.prototype) === Object.getPrototypeOf(ag())));
        let arrow = () => {};
        out.push("name=" + arrow.name + ":" + Object.getOwnPropertyDescriptor(arrow, "name").value);
        globalThis.__out = out.join("|");
        "#,
    );
    assert_eq!(
        out,
        "fa=1:5|fa=2:3|pa=x:1|ta=3:[object Uint8Array]|ag=true|name=arrow:arrow"
    );
}
