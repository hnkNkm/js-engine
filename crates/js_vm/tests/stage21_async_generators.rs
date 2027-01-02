use js_vm::{BufferHostHooks, JsValue, ObjectId, RealmId, Runtime, VmError};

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

fn eval_out(rt: &mut Runtime, ns: ObjectId, key: &str) -> String {
    let realm = rt.default_realm();
    let val = rt
        .get_object_prop_str(realm, ns, key)
        .unwrap_or_else(|e| panic!("failed to read {key}: {}", rt.format_error(&e)));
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

#[test]
fn async_generator_prototypes_methods_await_and_yield() {
    let mut rt = make_rt(false);
    let realm = rt.default_realm();
    let body = r#"
    const out = [];
    async function* ag(start) {
        const a = await Promise.resolve(start);
        const b = yield a + 1;
        yield Promise.resolve(b * 2);
        const c = yield { then(resolve) { resolve(b + 3); } };
        return [a, b, c].join(":");
    }
    const g = ag(10);
    out.push("tag=" + Object.prototype.toString.call(g));
    out.push("self=" + (g[Symbol.asyncIterator]() === g));
    const p = g.next();
    out.push("promise=" + (p instanceof Promise) + ":" + (typeof p.then === "function"));
    const r1 = await p;
    const r2 = await g.next(20);
    const r3 = await g.next();
    const r4 = await g.next(99);
    const r5 = await g.next();
    out.push("r1=" + r1.value + ":" + r1.done);
    out.push("r2=" + r2.value + ":" + r2.done);
    out.push("r3=" + r3.value + ":" + r3.done);
    out.push("r4=" + r4.value + ":" + r4.done);
    out.push("r5=" + r5.value + ":" + r5.done);

    const obj = {
        async *items() {
            yield "a";
            yield Promise.resolve("b");
        }
    };
    const ov = [];
    for await (const v of obj.items()) ov.push(v);
    out.push("obj=" + ov.join(","));

    const Host = class {
        async *items() {
            yield 1;
            yield Promise.resolve(2);
        }
    };
    const hv = [];
    for await (const v of new Host().items()) hv.push(v);
    out.push("cls=" + hv.join(","));

    const syncGen = (function* () {})();
    let syncOnAsync = false;
    try {
        Object.getPrototypeOf(g).next.call(syncGen);
    } catch (e) {
        syncOnAsync = e instanceof TypeError;
    }
    let asyncOnSync = false;
    try {
        Object.getPrototypeOf(syncGen).next.call(g);
    } catch (e) {
        asyncOnSync = e instanceof TypeError;
    }
    out.push("receivers=" + syncOnAsync + ":" + asyncOnSync);

    async function* ycatch() {
        try {
            yield Promise.reject("ybad");
        } catch (e) {
            yield "caught:" + e;
        }
    }
    const yc = ycatch();
    const y1 = await yc.next();
    const y2 = await yc.next();
    out.push("ycatch=" + y1.value + ":" + y1.done + ":" + y2.done);

    async function* ythrow() {
        yield Promise.reject("nope");
    }
    const yt = ythrow();
    const yr = await yt.next().then(
        (v) => "ok:" + v.value,
        (e) => "rej:" + e
    );
    out.push("ythrow=" + yr);

    async function* multi() {
        let total = 0;
        total += await Promise.resolve(1);
        total += await Promise.resolve(2);
        const got = yield total;
        total += await Promise.resolve(got);
        yield total;
    }
    const mg = multi();
    const m1 = await mg.next();
    const m2 = await mg.next(10);
    out.push("multi=" + m1.value + ":" + m1.done + ":" + m2.value + ":" + m2.done);

    // Async generator methods in arrows retain async context.
    const arrow = async (arr) => {
        const seen = [];
        for await (const v of arr) seen.push(v);
        return seen.join(",");
    };
    out.push("arrow=" + await arrow([Promise.resolve(7), 8]));

    globalThis.__out = out.join("|");
    "#;
    assert_eq!(
        run_async_out(&mut rt, realm, body),
        [
            "tag=[object AsyncGenerator]",
            "self=true",
            "promise=true:true",
            "r1=11:false",
            "r2=40:false",
            "r3=23:false",
            "r4=10:20:99:true",
            "r5=undefined:true",
            "obj=a,b",
            "cls=1,2",
            "receivers=true:true",
            "ycatch=caught:ybad:false:true",
            "ythrow=rej:nope",
            "multi=3:false:13:false",
            "arrow=7,8",
        ]
        .join("|")
    );
}

#[test]
fn async_generator_requests_queue_fifo() {
    let mut rt = make_rt(false);
    let realm = rt.default_realm();
    let body = r#"
    let release;
    const gate = new Promise((resolve) => { release = resolve; });
    const events = [];
    async function* q() {
        events.push("start");
        await gate;
        events.push("after-gate");
        const a = yield "a";
        events.push("a:" + a);
        const b = yield "b";
        events.push("b:" + b);
        const c = yield "c";
        events.push("c:" + c);
        return [a, b, c].join(",");
    }
    const g = q();
    const p1 = g.next();
    const p2 = g.next(1);
    const p3 = g.next(2);
    const p4 = g.next(3);
    const p5 = g.next(4);
    events.push("queued");
    const distinct = p1 !== p2 && p2 !== p3 && p3 !== p4 && p4 !== p5;
    const allPromises = [p1, p2, p3, p4, p5].every((p) => p instanceof Promise);
    const sameRealm = [p1, p2, p3, p4, p5].every((p) => p.constructor === Promise);
    release();
    const rs = await Promise.all([p1, p2, p3, p4, p5]);
    const fmt = (r) => (r.value === undefined ? "u" : r.value) + ":" + r.done;
    globalThis.__out = [
        "events=" + events.join(","),
        "distinct=" + distinct + ":" + allPromises + ":" + sameRealm,
        "results=" + rs.map(fmt).join("|"),
    ].join("|");
    "#;
    assert_eq!(
        run_async_out(&mut rt, realm, body),
        [
            "events=start,queued,after-gate,a:1,b:2,c:3",
            "distinct=true:true:true",
            "results=a:false|b:false|c:false|1,2,3:true|u:true",
        ]
        .join("|")
    );
}

#[test]
fn async_generator_return_throw_and_finally_semantics() {
    let mut rt = make_rt(false);
    let realm = rt.default_realm();
    let body = r#"
    const fmt = (r) => (r.value === undefined ? "u" : r.value) + ":" + r.done;
    const events = [];
    const finEvents = [];
    let release;
    const gate = new Promise((resolve) => { release = resolve; });
    let ran = false;
    async function* catcher() {
        try {
            yield "x";
            yield "y";
        } catch (e) {
            events.push("catch:" + e);
            yield "handled";
        } finally {
            events.push("finally");
        }
    }
    async function* uncaught() {
        yield 1;
        yield 2;
    }
    async function* fresh() {
        ran = true;
        yield 1;
    }
    async function* retgen() {
        yield 10;
        yield 20;
    }
    async function* qret() {
        await gate;
        yield 1;
        yield 2;
    }
    async function* fin() {
        try {
            yield 1;
        } finally {
            finEvents.push("fin");
        }
    }

    const cg = catcher();
    const c1 = await cg.next();
    const c2 = await cg.throw("boom");
    const c3 = await cg.next();

    const ug = uncaught();
    await ug.next();
    const ur = await ug.throw("err").then(
        (v) => "ok:" + fmt(v),
        (e) => "rej:" + e
    );
    const ua = await ug.next();
    const uth = await ug.throw("late").then(
        (v) => "ok:" + fmt(v),
        (e) => "rej:" + e
    );

    const fg = fresh();
    const fr = await fg.return(5);
    const fn = await fg.next();

    const rg = retgen();
    const r1 = await rg.next();
    const r2 = await rg.return(99);
    const r3 = await rg.next();
    const r4 = await rg.return(7);
    const r5 = await rg.throw("dead").then(
        (v) => "ok:" + fmt(v),
        (e) => "rej:" + e
    );

    const qg = qret();
    const qp1 = qg.next();
    const qp2 = qg.return(9);
    release();
    const [qr1, qr2] = await Promise.all([qp1, qp2]);

    const fg2 = fin();
    await fg2.next();
    const fdone = await fg2.next();

    globalThis.__out = [
        "c=" + fmt(c1) + "|" + fmt(c2) + "|" + fmt(c3),
        "catchEvents=" + events.join(","),
        "uncaught=" + ur + "|" + fmt(ua) + "|" + uth,
        "fresh=" + fmt(fr) + "|ran=" + ran + "|" + fmt(fn),
        "rg=" + fmt(r1) + "|" + fmt(r2) + "|" + fmt(r3) + "|" + fmt(r4) + "|" + r5,
        "qret=" + fmt(qr1) + "|" + fmt(qr2),
        "fin=" + fdone.done + "|" + finEvents.join(","),
    ].join("|");
    "#;
    assert_eq!(
        run_async_out(&mut rt, realm, body),
        [
            "c=x:false|handled:false|u:true",
            "catchEvents=catch:boom,finally",
            "uncaught=rej:err|u:true|rej:late",
            "fresh=5:true|ran=false|u:true",
            "rg=10:false|99:true|u:true|7:true|rej:dead",
            "qret=1:false|9:true",
            "fin=true|fin",
        ]
        .join("|")
    );
}

#[test]
fn for_await_sync_and_async_iterables_and_errors() {
    let mut rt = make_rt(false);
    let realm = rt.default_realm();
    let body = r#"
    const out = [];
    const counts = { sync: 0, async: 0, breakNext: 0 };

    let sum = 0;
    for await (const v of [Promise.resolve(1), 2, Promise.resolve(3), 4]) sum += v;
    out.push("arr=" + sum);

    let s = "";
    for await (const c of "ab") s += c;
    out.push("str=" + s);

    const syncCustom = {
        [Symbol.iterator]() {
            let i = 0;
            return {
                next() {
                    counts.sync++;
                    return i < 3
                        ? { value: Promise.resolve(i++ * 10), done: false }
                        : { value: undefined, done: true };
                }
            };
        }
    };
    const syncVals = [];
    for await (const v of syncCustom) syncVals.push(v);
    out.push("sync=" + syncVals.join(",") + "|calls=" + counts.sync);

    const asyncIterable = {
        [Symbol.asyncIterator]() {
            let i = 0;
            return {
                next() {
                    counts.async++;
                    if (i >= 2) return Promise.resolve({ done: true });
                    const value = Promise.resolve(100 + i);
                    i++;
                    return Promise.resolve({ value, done: false });
                }
            };
        }
    };
    const asyncVals = [];
    for await (const v of asyncIterable) asyncVals.push(v);
    out.push("async=" + asyncVals.join(",") + "|calls=" + counts.async);

    const fallback = {
        [Symbol.asyncIterator]: null,
        [Symbol.iterator]() {
            return [7, 8][Symbol.iterator]();
        }
    };
    const fb = [];
    for await (const v of fallback) fb.push(v);
    out.push("fallback=" + fb.join(","));

    function* src() {
        yield Promise.resolve("s1");
        yield "s2";
    }
    const sv = [];
    for await (const v of src()) sv.push(v);
    out.push("gen=" + sv.join(","));

    async function* mapper() {
        for await (const v of [Promise.resolve(1), Promise.resolve(2)]) {
            yield v * 10;
        }
    }
    const mapped = [];
    for await (const v of mapper()) mapped.push(v);
    out.push("mapper=" + mapped.join(","));

    const ds = [];
    for await (const [a, b] of [[1, 2], [3, 4]]) {
        ds.push(a + b);
    }
    out.push("destruct=" + ds.join(","));

    const breakIterable = {
        [Symbol.asyncIterator]() {
            let i = 0;
            return {
                next() {
                    counts.breakNext++;
                    return Promise.resolve({ value: i++, done: false });
                }
            };
        }
    };
    const brk = [];
    for await (const v of breakIterable) {
        brk.push(v);
        if (v === 2) break;
    }
    out.push("break=" + brk.join(",") + "|calls=" + counts.breakNext);

    let vErr = "";
    try {
        for await (const v of [1, Promise.reject("bad-promise")]) {}
    } catch (e) {
        vErr = "val:" + e;
    }
    out.push("err1=" + vErr);

    let syncNextErr = "";
    try {
        for await (const v of {
            [Symbol.iterator]() {
                return { next() { throw new Error("syncnext"); } };
            }
        }) {}
    } catch (e) {
        syncNextErr = e.message;
    }
    out.push("err2=" + syncNextErr);

    let iterErr = "";
    try {
        for await (const v of {
            [Symbol.asyncIterator]() {
                return { next() { throw new Error("nextfail"); } };
            }
        }) {}
    } catch (e) {
        iterErr = e.message;
    }
    out.push("err3=" + iterErr);

    let rejIter = "";
    try {
        for await (const v of {
            [Symbol.asyncIterator]() {
                return { next() { return Promise.reject("nextrej"); } };
            }
        }) {}
    } catch (e) {
        rejIter = "rej:" + e;
    }
    out.push("err4=" + rejIter);

    let badMethod = false;
    try {
        for await (const v of { [Symbol.asyncIterator]: 42 }) {}
    } catch (e) {
        badMethod = e instanceof TypeError;
    }
    out.push("badMethod=" + badMethod);

    let badResult = false;
    try {
        for await (const v of {
            [Symbol.asyncIterator]() {
                return { next() { return Promise.resolve(42); } };
            }
        }) {}
    } catch (e) {
        badResult = e instanceof TypeError;
    }
    out.push("badResult=" + badResult);

    const arrow = async (arr) => {
        const r = [];
        for await (const v of arr) r.push(v);
        return r.join(":");
    };
    out.push("arrow=" + await arrow([Promise.resolve("x"), "y"]));

    globalThis.__out = out.join("|");
    "#;
    assert_eq!(
        run_async_out(&mut rt, realm, body),
        [
            "arr=10",
            "str=ab",
            "sync=0,10,20|calls=4",
            "async=[object Promise],[object Promise]|calls=3",
            "fallback=7,8",
            "gen=s1,s2",
            "mapper=10,20",
            "destruct=3,7",
            "break=0,1,2|calls=3",
            "err1=val:bad-promise",
            "err2=syncnext",
            "err3=nextfail",
            "err4=rej:nextrej",
            "badMethod=true",
            "badResult=true",
            "arrow=x:y",
        ]
        .join("|")
    );
}

#[test]
fn for_await_parser_context_and_rejections() {
    let mut rt = make_rt(false);
    let realm = rt.default_realm();

    assert_syntax_error(&mut rt, realm, "for await (const x of []) {}");
    assert_syntax_error(
        &mut rt,
        realm,
        "function f() { for await (const x of []) {} }",
    );
    assert_syntax_error(
        &mut rt,
        realm,
        "async function f() { for await (const x in []) {} }",
    );
    assert_syntax_error(&mut rt, realm, "async function f() { for await (;;) {} }");
    assert_syntax_error(&mut rt, realm, "for await (const x in []) {}");
    assert_syntax_error(
        &mut rt,
        realm,
        "const f = () => { for await (const x of []) {} };",
    );
    assert!(rt
        .eval_script(
            realm,
            "async function ok() { for await (const x of [1]) {} } ok();",
            false,
        )
        .is_ok());
    rt.drain_microtasks(realm).expect("drain");
    assert!(rt
        .eval_script(
            realm,
            "async function* okGen() { for await (const x of [1]) { yield x; } } okGen();",
            false,
        )
        .is_ok());
    rt.drain_microtasks(realm).expect("drain");

    let err = rt
        .eval_module(
            realm,
            "",
            "./bad_sync_for_await.mjs",
            Some("export function f() { for await (const x of []) {} }"),
            false,
        )
        .expect_err("for-await in sync module function must be a SyntaxError");
    assert!(
        matches!(err, VmError::SyntaxError(_)),
        "expected SyntaxError, got {err:?}"
    );
    let err = rt
        .eval_module(
            realm,
            "",
            "./bad_static_for_await.mjs",
            Some("class C { static { for await (const x of []) {} } }"),
            false,
        )
        .expect_err("for-await in class static block must be a SyntaxError");
    assert!(
        matches!(err, VmError::SyntaxError(_)),
        "expected SyntaxError, got {err:?}"
    );
}

#[test]
fn module_top_level_for_await() {
    let mut rt = make_rt(false);
    let realm = rt.default_realm();
    let src = r#"
    const vals = [];
    for await (const v of [Promise.resolve(1), 2, Promise.resolve(3)]) vals.push(v);
    const asyncIterable = {
        [Symbol.asyncIterator]() {
            let i = 0;
            return {
                next() {
                    return Promise.resolve(
                        i < 2 ? { value: Promise.resolve(10 + i++), done: false } : { done: true }
                    );
                }
            };
        }
    };
    for await (const v of asyncIterable) vals.push(v);
    export const out = vals.join(",");
    export const after = await Promise.resolve(vals.length);
    "#;
    let ns = rt
        .eval_module(realm, "", "./for_await_module.mjs", Some(src), false)
        .expect("module evaluation should suspend on for-await");
    let before = rt.get_object_prop_str(realm, ns, "out");
    assert!(
        matches!(before, Err(VmError::ReferenceError(_))),
        "expected TDZ ReferenceError before drain, got {before:?}"
    );
    rt.drain_microtasks(realm).expect("drain");
    assert_eq!(
        eval_out(&mut rt, ns, "out"),
        "1,2,3,[object Promise],[object Promise]"
    );
    assert_eq!(eval_out(&mut rt, ns, "after"), "5");
}

#[test]
fn stress_gc_async_generator_queues_and_for_await() {
    let mut rt = make_rt(true);
    let realm = rt.default_realm();
    let body = r#"
    const results = [];
    for (let r = 0; r < 10; r++) {
        async function* gen(base) {
            const a = await Promise.resolve(base);
            const b = yield Promise.resolve(a + 1);
            yield { then(res) { res(b * 2); } };
            return base + "done";
        }
        const g = gen(r);
        const ps = [g.next(), g.next(50), g.next(), g.next()];
        const rs = await Promise.all(ps);
        const fmt = (x) => (x.value === undefined ? "u" : x.value) + ":" + x.done;
        results.push(rs.map(fmt).join(","));

        let sum = 0;
        for await (const v of [Promise.resolve(r), r + 1]) sum += v;
        results.push("sum=" + sum);

        async function* inner() {
            yield Promise.resolve(r);
            return "end";
        }
        async function* outer() {
            const ret = yield* inner();
            yield ret;
        }
        const ys = [];
        for await (const v of outer()) ys.push(v);
        results.push("ys=" + ys.join(","));
    }
    globalThis.__out = results.join("|");
    "#;
    let expected = (0..10)
        .map(|r| {
            format!(
                "{}:false,100:false,{}done:true,u:true|sum={}|ys={},end",
                r + 1,
                r,
                2 * r + 1,
                r
            )
        })
        .collect::<Vec<_>>()
        .join("|");
    assert_eq!(run_async_out(&mut rt, realm, body), expected);

    // Pending async generator queue under explicit GC + stress GC.
    let mut rt = make_rt(true);
    let realm = rt.default_realm();
    let setup = r#"
    globalThis.__out = [];
    let releaseGate;
    const gate = new Promise((resolve) => { releaseGate = resolve; });
    globalThis.__release = releaseGate;
    async function* pending() {
        await gate;
        const sent = yield Promise.resolve("a");
        yield { then(res) { res("b:" + sent); } };
        return "end";
    }
    const g = pending();
    const p1 = g.next();
    const p2 = g.next(7);
    const p3 = g.next();
    const p4 = g.next();
    Promise.all([p1, p2, p3, p4]).then((rs) => {
        globalThis.__out = rs.map((r) => (r.value === undefined ? "u" : r.value) + ":" + r.done);
    });
    globalThis.__hold = g;
    "#;
    rt.eval_script(realm, setup, false).expect("setup script");
    rt.collect_garbage();
    let release = rt.get_global_str(realm, "__release");
    rt.call_value(realm, release, JsValue::UNDEFINED, &[])
        .expect("release gate");
    rt.drain_microtasks(realm).expect("drain pending queue");
    assert_eq!(
        eval_string(&mut rt, realm, "globalThis.__out.join('|')"),
        "a:false|b:7:false|end:true|u:true"
    );
}
