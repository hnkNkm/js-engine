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

#[test]
fn for_of_loop_body_iterator_close_and_finally_order() {
    let mut rt = make_rt(false);
    let realm = rt.default_realm();
    let out = eval_string(
        &mut rt,
        realm,
        r#"
        const out = [];
        function makeIter(name, log, opts = {}) {
            let i = 0;
            const it = {
                next() {
                    log.push(name + ".next");
                    return { value: i++, done: i > (opts.limit || 3) };
                },
            };
            if (opts.noReturn !== true) {
                if (opts.nonCallableReturn) it.return = 42;
                else if (opts.returnThrow) it.return = function () { log.push(name + ".return"); throw new Error("retfail"); };
                else it.return = function () { log.push(name + ".return"); return { done: true }; };
            }
            return { [Symbol.iterator]() { log.push(name + ".iter"); return it; } };
        }
        {
            const log = [];
            for (const x of makeIter("a", log)) { log.push("body" + x); if (x === 1) break; }
            out.push("break=" + log.join(","));
        }
        {
            const log = [];
            for (const x of makeIter("b", log)) { if (x === 1) continue; log.push("body" + x); if (x === 2) break; }
            out.push("continue=" + log.join(","));
        }
        {
            const log = [];
            try {
                for (const x of makeIter("c", log)) { log.push("body" + x); if (x === 1) throw new Error("bodyfail"); }
            } catch (e) { log.push("caught:" + e.message); }
            out.push("throw=" + log.join(","));
        }
        {
            const log = [];
            function f() {
                for (const x of makeIter("d", log)) { log.push("body" + x); return "R"; }
            }
            out.push("return=" + f() + ":" + log.join(","));
        }
        {
            const log = [];
            outer: for (const x of makeIter("o", log)) {
                for (const y of makeIter("i", log)) { log.push("body"); break outer; }
            }
            out.push("labelBreak=" + log.join(","));
        }
        {
            const log = [];
            outer: for (const x of makeIter("o2", log, { limit: 2 })) {
                for (const y of makeIter("i2", log, { limit: 2 })) {
                    if (x === 0) continue outer;
                    log.push("body" + x + y);
                    break;
                }
            }
            out.push("labelContinue=" + log.join(","));
        }
        {
            const log = [];
            for (const x of makeIter("f", log)) {
                try { log.push("body" + x); if (x === 0) break; } finally { log.push("finally"); }
            }
            out.push("finally=" + log.join(","));
        }
        {
            const log = [];
            outer2: for (const x of makeIter("O", log)) {
                try {
                    for (const y of makeIter("I", log)) {
                        try { break outer2; } finally { log.push("fin2"); }
                    }
                } finally { log.push("fin1"); }
            }
            out.push("nestedFinally=" + log.join(","));
        }
        {
            const log = [];
            function g() {
                for (const x of makeIter("r", log, { returnThrow: true })) { return "val"; }
            }
            try { out.push("returnCloseThrow=" + g()); }
            catch (e) { out.push("returnCloseThrow=caught:" + e.message + ":" + log.join(",")); }
        }
        {
            const log = [];
            try { for (const x of makeIter("bt", log, { returnThrow: true })) { break; } }
            catch (e) { out.push("breakCloseThrow=" + e.message + ":" + log.join(",")); }
        }
        {
            const log = [];
            try { for (const x of makeIter("tb", log, { returnThrow: true })) { throw new Error("orig"); } }
            catch (e) { out.push("throwBodyCloseThrow=" + e.message + ":" + log.join(",")); }
        }
        {
            const log = [];
            for (const x of makeIter("m", log, { noReturn: true })) { log.push("body" + x); break; }
            out.push("missingReturn=" + log.join(","));
        }
        {
            const log = [];
            try { for (const x of makeIter("n", log, { nonCallableReturn: true })) { break; } }
            catch (e) { out.push("nonCallableBreak=" + e.name + ":" + log.join(",")); }
        }
        {
            const log = [];
            try { for (const x of makeIter("n2", log, { nonCallableReturn: true })) { throw new Error("orig2"); } }
            catch (e) { out.push("nonCallableThrow=" + e.message + ":" + log.join(",")); }
        }
        {
            const log = [];
            const iter = {
                [Symbol.iterator]() {
                    return {
                        next() { log.push("next"); return { value: undefined, done: false }; },
                        return() { log.push("return"); return { done: true }; },
                    };
                },
            };
            try {
                for (const [x = (() => { throw new Error("bindfail"); })()] of iter) {}
            } catch (e) { log.push("caught:" + e.message); }
            out.push("bindingThrow=" + log.join(","));
        }
        out.join("|");
        "#,
    );
    assert_eq!(
        out,
        [
            "break=a.iter,a.next,body0,a.next,body1,a.return",
            "continue=b.iter,b.next,body0,b.next,b.next,body2,b.return",
            "throw=c.iter,c.next,body0,c.next,body1,c.return,caught:bodyfail",
            "return=R:d.iter,d.next,body0,d.return",
            "labelBreak=o.iter,o.next,i.iter,i.next,body,i.return,o.return",
            "labelContinue=o2.iter,o2.next,i2.iter,i2.next,i2.return,o2.next,i2.iter,i2.next,body10,i2.return,o2.next",
            "finally=f.iter,f.next,body0,finally,f.return",
            "nestedFinally=O.iter,O.next,I.iter,I.next,fin2,I.return,fin1,O.return",
            "returnCloseThrow=caught:retfail:r.iter,r.next,r.return",
            "breakCloseThrow=retfail:bt.iter,bt.next,bt.return",
            "throwBodyCloseThrow=orig:tb.iter,tb.next,tb.return",
            "missingReturn=m.iter,m.next,body0",
            "nonCallableBreak=TypeError:n.iter,n.next",
            "nonCallableThrow=orig2:n2.iter,n2.next",
            "bindingThrow=next,return,caught:cannot read property 'Symbol(0)' of null or undefined",
        ]
        .join("|")
    );
}

#[test]
fn for_await_iterator_close_async_and_sync_fallback() {
    let mut rt = make_rt(false);
    let realm = rt.default_realm();
    let out = run_async_out(
        &mut rt,
        realm,
        r#"
        const log = [];
        const out = [];
        function makeAsync(name, opts = {}) {
            let i = 0;
            const it = {
                next() {
                    log.push(name + ".next");
                    if (opts.nextThrow) return Promise.reject("nextrej");
                    return Promise.resolve({ value: i++, done: i > (opts.limit || 3) });
                },
            };
            if (opts.noReturn !== true) {
                if (opts.nonCallableReturn) it.return = 42;
                else if (opts.returnReject) it.return = () => { log.push(name + ".return"); return Promise.reject("retrej"); };
                else if (opts.returnPrimitive) it.return = () => { log.push(name + ".return"); return Promise.resolve(42); };
                else it.return = () => { log.push(name + ".return"); return Promise.resolve({ done: true }); };
            }
            return { [Symbol.asyncIterator]() { log.push(name + ".iter"); return it; } };
        }
        const syncIt = {
            [Symbol.iterator]() {
                let i = 0;
                log.push("s.iter");
                return {
                    next() { log.push("s.next"); return { value: i++, done: false }; },
                    return() { log.push("s.return"); return { done: true }; },
                };
            },
        };
        const syncIt2 = {
            [Symbol.iterator]() {
                let i = 0;
                return {
                    next() { return { value: i++, done: false }; },
                    return() { log.push("s2.return"); throw new Error("s2ret"); },
                };
            },
        };
        const syncIt3 = {
            [Symbol.iterator]() {
                let i = 0;
                return { next() { return { value: i++, done: false }; } };
            },
        };

        for await (const x of makeAsync("b")) { log.push("body" + x); if (x === 1) break; }
        out.push("break=" + log.join(","));
        log.length = 0;
        for await (const x of makeAsync("c")) { if (x === 1) continue; log.push("body" + x); if (x === 2) break; }
        out.push("continue=" + log.join(","));
        log.length = 0;
        try { for await (const x of makeAsync("d")) { throw new Error("boom"); } }
        catch (e) { log.push("caught:" + e.message); }
        out.push("throw=" + log.join(","));
        log.length = 0;
        async function retFromLoop() {
            for await (const x of makeAsync("e")) { return "R"; }
        }
        out.push("return=" + (await retFromLoop()) + ":" + log.join(","));
        log.length = 0;
        outer: for await (const x of makeAsync("O")) {
            for await (const y of makeAsync("I")) { log.push("body"); break outer; }
        }
        out.push("label=" + log.join(","));
        log.length = 0;
        try { for await (const x of makeAsync("r", { returnReject: true })) { break; } }
        catch (e) { out.push("returnReject=" + e + ":" + log.join(",")); }
        log.length = 0;
        try { for await (const x of makeAsync("t", { returnReject: true })) { throw new Error("orig"); } }
        catch (e) { out.push("throwReturnReject=" + e.message + ":" + log.join(",")); }
        log.length = 0;
        try { for await (const x of makeAsync("p", { returnPrimitive: true })) { break; } }
        catch (e) { out.push("returnPrimitive=" + e.name + ":" + log.join(",")); }
        log.length = 0;
        try { for await (const x of makeAsync("n", { nonCallableReturn: true })) { break; } }
        catch (e) { out.push("nonCallable=" + e.name + ":" + log.join(",")); }
        log.length = 0;
        for await (const x of makeAsync("m", { noReturn: true })) { log.push("body" + x); break; }
        out.push("missing=" + log.join(","));
        log.length = 0;
        for await (const x of syncIt) { log.push("sbody" + x); if (x === 1) break; }
        out.push("fallback=" + log.join(","));
        log.length = 0;
        try { for await (const x of syncIt2) { break; } }
        catch (e) { out.push("fallbackThrow=" + e.message + ":" + log.join(",")); }
        log.length = 0;
        for await (const x of syncIt3) { log.push("s3body" + x); break; }
        out.push("fallbackMissing=" + log.join(","));
        log.length = 0;
        try { for await (const x of syncIt2) { throw new Error("orig3"); } }
        catch (e) { out.push("fallbackBodyThrow=" + e.message + ":" + log.join(",")); }
        log.length = 0;
        const valueRejectIt = {
            [Symbol.iterator]() {
                return {
                    next() { return { value: Promise.reject("vrej"), done: false }; },
                    return() { log.push("closed"); return {}; },
                };
            },
        };
        try { for await (const x of valueRejectIt) {} }
        catch (e) { log.push("rej:" + e); }
        out.push("valueRejectClose=" + log.join(","));
        globalThis.__out = out.join("|");
        "#,
    );
    assert_eq!(
        out,
        [
            "break=b.iter,b.next,body0,b.next,body1,b.return",
            "continue=c.iter,c.next,body0,c.next,c.next,body2,c.return",
            "throw=d.iter,d.next,d.return,caught:boom",
            "return=R:e.iter,e.next,e.return",
            "label=O.iter,O.next,I.iter,I.next,body,I.return,O.return",
            "returnReject=retrej:r.iter,r.next,r.return",
            "throwReturnReject=orig:t.iter,t.next,t.return",
            "returnPrimitive=TypeError:p.iter,p.next,p.return",
            "nonCallable=TypeError:n.iter,n.next",
            "missing=m.iter,m.next,body0",
            "fallback=s.iter,s.next,sbody0,s.next,sbody1,s.return",
            "fallbackThrow=s2ret:s2.return",
            "fallbackMissing=s3body0",
            "fallbackBodyThrow=orig3:s2.return",
            "valueRejectClose=closed,rej:vrej",
        ]
        .join("|")
    );
}

#[test]
fn yield_star_forwards_next_throw_return_sync_and_async() {
    let mut rt = make_rt(false);
    let realm = rt.default_realm();
    let out = run_async_out(
        &mut rt,
        realm,
        r#"
        const log = [];
        const out = [];
        function makeSync(name, opts = {}) {
            let i = 0;
            const it = {
                next(...args) {
                    log.push(name + ".next(" + args.map((a) => JSON.stringify(a)).join(",") + ")");
                    if (opts.doneAt !== undefined && i >= opts.doneAt) return { value: "END", done: true };
                    return { value: name + i++, done: false };
                },
            };
            if (!opts.noThrow) {
                it.throw = function (...args) {
                    log.push(name + ".throw(" + args.map((a) => JSON.stringify(a)).join(",") + ")");
                    if (opts.throwDone) return { value: "THEND", done: true };
                    return { value: name + "T" + args[0], done: false };
                };
            }
            if (!opts.noReturn) {
                it.return = function (...args) {
                    log.push(name + ".return(" + args.map((a) => JSON.stringify(a)).join(",") + ")");
                    if (opts.returnDone === false) return { value: name + "R" + args[0], done: false };
                    return { value: "R:" + args[0], done: true };
                };
            }
            return { [Symbol.iterator]() { log.push(name + ".iter"); return it; } };
        }
        function makeAsync(name, opts = {}) {
            let i = 0;
            const it = {
                next(...args) {
                    log.push(name + ".next(" + args.map((a) => JSON.stringify(a)).join(",") + ")");
                    if (opts.doneAt !== undefined && i >= opts.doneAt) return Promise.resolve({ value: "END", done: true });
                    return Promise.resolve({ value: name + i++, done: false });
                },
            };
            if (!opts.noThrow) {
                it.throw = function (...args) {
                    log.push(name + ".throw(" + args.map((a) => JSON.stringify(a)).join(",") + ")");
                    if (opts.throwDone) return Promise.resolve({ value: "THEND", done: true });
                    return Promise.resolve({ value: name + "T" + args[0], done: false });
                };
            }
            if (!opts.noReturn) {
                it.return = function (...args) {
                    log.push(name + ".return(" + args.map((a) => JSON.stringify(a)).join(",") + ")");
                    if (opts.returnDone === false) return Promise.resolve({ value: name + "R" + args[0], done: false });
                    return Promise.resolve({ value: "R:" + args[0], done: true });
                };
            }
            return { [Symbol.asyncIterator]() { log.push(name + ".iter"); return it; } };
        }
        const syncFallback = {
            [Symbol.iterator]() {
                let i = 0;
                log.push("sf.iter");
                return {
                    next(...args) {
                        log.push("sf.next(" + args.map((a) => JSON.stringify(a)).join(",") + ")");
                        return { value: Promise.resolve(i++), done: false };
                    },
                    return(...args) {
                        log.push("sf.return(" + args.map((a) => JSON.stringify(a)).join(",") + ")");
                        return { value: "SR" + args[0], done: true };
                    },
                    throw(...args) {
                        log.push("sf.throw(" + args.map((a) => JSON.stringify(a)).join(",") + ")");
                        return { value: "ST" + args[0], done: false };
                    },
                };
            },
        };
        const asyncPromiseValues = {
            [Symbol.asyncIterator]() {
                let i = 0;
                return {
                    next() { return Promise.resolve({ value: Promise.resolve("pv" + i++), done: false }); },
                    return() { return Promise.resolve({ value: "done", done: true }); },
                };
            },
        };
        function* syncOuter1() { const r = yield* makeSync("a"); yield "after:" + r; }
        function* syncOuter2() { try { yield* makeSync("b"); } catch (e) { yield "caught:" + e; } }
        function* syncOuter3() { try { yield* makeSync("c", { noThrow: true }); } catch (e) { yield "err:" + e.name; } }
        function* syncOuter5() { yield* makeSync("d"); yield "never"; }
        function* syncOuter6() { const r = yield* makeSync("e", { returnDone: false }); yield "after:" + r; }
        function* syncOuter7() { yield* makeSync("f", { noReturn: true }); yield "never"; }
        function* syncOuter8() { const r = yield* makeSync("g", { throwDone: true }); yield "val:" + r; }
        function* syncOuter9() { try { yield* makeSync("h"); } finally { log.push("outerfin"); } }
        function* syncOuter10() { const r = yield* makeSync("i", { doneAt: 1 }); yield "r:" + r; }
        async function* asyncOuter1() { const r = yield* makeAsync("aa"); yield "after:" + r; }
        async function* asyncOuter2() { try { yield* makeAsync("ab"); } catch (e) { yield "caught:" + e; } }
        async function* asyncOuter3() { try { yield* makeAsync("ac", { noThrow: true }); } catch (e) { yield "err:" + e.name; } }
        async function* asyncOuter5() { yield* makeAsync("ad"); yield "never"; }
        async function* asyncOuter6() { const r = yield* makeAsync("ae", { returnDone: false }); yield "after:" + r; }
        async function* asyncOuter7() { yield* makeAsync("af", { noReturn: true }); yield "never"; }
        async function* asyncOuter9() {
            try { yield* makeAsync("ah"); }
            finally { log.push("outerfin"); await Promise.resolve(); log.push("outerfin2"); }
        }
        async function* asyncSyncFallback() { const r = yield* syncFallback; yield "after:" + r; }
        async function* asyncPromiseVals() { const r = yield* asyncPromiseValues; yield "r:" + r; }

        // sync yield* forwarding
        let g = syncOuter1();
        out.push("s1=" + JSON.stringify(g.next()) + JSON.stringify(g.next(5)) + JSON.stringify(g.next(6)) + JSON.stringify(g.next()));
        log.length = 0;
        g = syncOuter2();
        out.push("s2=" + JSON.stringify(g.next()) + JSON.stringify(g.throw("boom")) + JSON.stringify(g.next("x")));
        log.length = 0;
        g = syncOuter3();
        out.push("s3=" + JSON.stringify(g.next()) + JSON.stringify(g.throw("bad")) + JSON.stringify(g.next()));
        log.length = 0;
        g = syncOuter5(); g.next();
        out.push("s5=" + JSON.stringify(g.return(42)) + JSON.stringify(g.next()) + ":" + log.join(","));
        log.length = 0;
        g = syncOuter6(); g.next();
        out.push("s6=" + JSON.stringify(g.return(7)) + JSON.stringify(g.next(8)) + JSON.stringify(g.next(9)));
        log.length = 0;
        g = syncOuter7(); g.next();
        out.push("s7=" + JSON.stringify(g.return(9)) + JSON.stringify(g.next()) + ":" + log.join(","));
        log.length = 0;
        g = syncOuter8(); g.next();
        out.push("s8=" + JSON.stringify(g.throw("x")) + JSON.stringify(g.next()));
        log.length = 0;
        g = syncOuter9(); g.next();
        out.push("s9=" + JSON.stringify(g.return(3)) + ":" + log.join(","));
        log.length = 0;
        g = syncOuter10();
        out.push("s10=" + JSON.stringify(g.next()) + JSON.stringify(g.next()));
        log.length = 0;

        // async yield* forwarding
        g = asyncOuter1();
        out.push("a1=" + JSON.stringify(await g.next()) + JSON.stringify(await g.next(5)) + JSON.stringify(await g.next(6)) + JSON.stringify(await g.next()));
        log.length = 0;
        g = asyncOuter2();
        out.push("a2=" + JSON.stringify(await g.next()) + JSON.stringify(await g.throw("boom")) + JSON.stringify(await g.next("x")));
        log.length = 0;
        g = asyncOuter3();
        out.push("a3=" + JSON.stringify(await g.next()) + JSON.stringify(await g.throw("bad")) + JSON.stringify(await g.next()));
        log.length = 0;
        g = asyncOuter5(); await g.next();
        out.push("a5=" + JSON.stringify(await g.return(42)) + JSON.stringify(await g.next()) + ":" + log.join(","));
        log.length = 0;
        g = asyncOuter6(); await g.next();
        out.push("a6=" + JSON.stringify(await g.return(7)) + JSON.stringify(await g.next(8)) + JSON.stringify(await g.next(9)));
        log.length = 0;
        g = asyncOuter7(); await g.next();
        out.push("a7=" + JSON.stringify(await g.return(9)) + JSON.stringify(await g.next()) + ":" + log.join(","));
        log.length = 0;
        g = asyncOuter9(); await g.next();
        out.push("a9=" + JSON.stringify(await g.return(3)) + ":" + log.join(","));
        log.length = 0;
        g = asyncSyncFallback();
        out.push("sf=" + JSON.stringify(await g.next()) + JSON.stringify(await g.next(4)) + JSON.stringify(await g.next(5)) + JSON.stringify(await g.next(6)));
        log.length = 0;
        g = asyncSyncFallback(); await g.next();
        out.push("sfret=" + JSON.stringify(await g.return(8)) + ":" + log.join(","));
        log.length = 0;
        g = asyncSyncFallback(); await g.next();
        out.push("sfthrow=" + JSON.stringify(await g.throw("boom")) + ":" + log.join(","));
        log.length = 0;
        g = asyncPromiseVals();
        const pv1 = await g.next();
        const pv2 = await g.return(1);
        out.push("pv=" + (pv1.value instanceof Promise) + ":" + pv1.done + ":" + JSON.stringify(pv2));
        globalThis.__out = out.join("|");
        "#,
    );
    assert_eq!(
        out,
        [
            "s1={\"value\":\"a0\",\"done\":false}{\"value\":\"a1\",\"done\":false}{\"value\":\"a2\",\"done\":false}{\"value\":\"a3\",\"done\":false}",
            "s2={\"value\":\"b0\",\"done\":false}{\"value\":\"bTboom\",\"done\":false}{\"value\":\"b1\",\"done\":false}",
            "s3={\"value\":\"c0\",\"done\":false}{\"value\":\"err:TypeError\",\"done\":false}{\"done\":true}",
            "s5={\"value\":\"R:42\",\"done\":true}{\"done\":true}:d.iter,d.next(),d.return(42)",
            "s6={\"value\":\"eR7\",\"done\":false}{\"value\":\"e1\",\"done\":false}{\"value\":\"e2\",\"done\":false}",
            "s7={\"value\":9,\"done\":true}{\"done\":true}:f.iter,f.next()",
            "s8={\"value\":\"val:THEND\",\"done\":false}{\"done\":true}",
            "s9={\"value\":\"R:3\",\"done\":true}:h.iter,h.next(),h.return(3),outerfin",
            "s10={\"value\":\"i0\",\"done\":false}{\"value\":\"r:END\",\"done\":false}",
            "a1={\"value\":\"aa0\",\"done\":false}{\"value\":\"aa1\",\"done\":false}{\"value\":\"aa2\",\"done\":false}{\"value\":\"aa3\",\"done\":false}",
            "a2={\"value\":\"ab0\",\"done\":false}{\"value\":\"abTboom\",\"done\":false}{\"value\":\"ab1\",\"done\":false}",
            "a3={\"value\":\"ac0\",\"done\":false}{\"value\":\"err:TypeError\",\"done\":false}{\"done\":true}",
            "a5={\"value\":\"R:42\",\"done\":true}{\"done\":true}:ad.iter,ad.next(),ad.return(42)",
            "a6={\"value\":\"aeR7\",\"done\":false}{\"value\":\"ae1\",\"done\":false}{\"value\":\"ae2\",\"done\":false}",
            "a7={\"value\":9,\"done\":true}{\"done\":true}:af.iter,af.next()",
            "a9={\"value\":\"R:3\",\"done\":true}:ah.iter,ah.next(),ah.return(3),outerfin,outerfin2",
            "sf={\"value\":0,\"done\":false}{\"value\":1,\"done\":false}{\"value\":2,\"done\":false}{\"value\":3,\"done\":false}",
            "sfret={\"value\":\"SR8\",\"done\":true}:sf.iter,sf.next(),sf.return(8)",
            "sfthrow={\"value\":\"STboom\",\"done\":false}:sf.iter,sf.next(),sf.throw(\"boom\")",
            "pv=true:false:{\"value\":\"done\",\"done\":true}",
        ]
        .join("|")
    );
}

#[test]
fn generator_return_runs_pending_finally_sync_and_async() {
    let mut rt = make_rt(false);
    let realm = rt.default_realm();
    let out = run_async_out(
        &mut rt,
        realm,
        r#"
        const log = [];
        const out = [];
        async function* ag1() {
            try { yield 1; log.push("after1"); }
            finally { log.push("fin-start"); await Promise.resolve(); log.push("fin-end"); }
            yield 2;
        }
        async function* ag2() { try { yield 1; } finally { log.push("fin"); return 99; } }
        async function* ag3() { try { yield 1; } finally { log.push("fin"); throw new Error("finerr"); } }
        async function* ag4() { try { yield 1; } finally { log.push("fin"); } }
        async function* ag6() {
            try { try { yield 1; } finally { log.push("inner"); await Promise.resolve(); } }
            finally { log.push("outer"); }
        }
        async function* ag7() {
            try { yield 1; } catch (e) { log.push("catch:" + e); } finally { log.push("fin"); }
            yield 2;
        }
        async function* agYieldFin() { try { yield 1; } finally { yield 2; } }
        function* sg1() { try { yield 1; log.push("after1"); } finally { log.push("fin"); } yield 2; }
        function* sg2() { try { yield 1; } finally { log.push("fin"); return 99; } }
        function* sg3() { try { yield 1; } finally { log.push("fin"); throw new Error("finerr"); } }
        function* sg4() { try { yield 1; } finally { log.push("fin"); } }
        function* sg5() { try { yield 1; } catch (e) { log.push("catch:" + e); } finally { log.push("fin"); } yield 2; }
        function* sgYieldFin() { try { yield 1; } finally { yield 2; } }
        function* innerGen() { try { yield 1; } finally { log.push("innerfin"); } }
        function* outerGen() { try { yield* innerGen(); } finally { log.push("outerfin"); } }

        let g = ag1();
        out.push("a1=" + JSON.stringify(await g.next()) + JSON.stringify(await g.return(42)) + JSON.stringify(await g.next()) + ":" + log.join(","));
        log.length = 0;
        g = ag2(); await g.next();
        out.push("a2=" + JSON.stringify(await g.return(5)) + JSON.stringify(await g.next()) + ":" + log.join(","));
        log.length = 0;
        g = ag3(); await g.next();
        out.push("a3=" + await g.return(5).then((v) => "ok:" + JSON.stringify(v), (e) => "rej:" + e.message) + ":" + log.join(","));
        log.length = 0;
        g = ag4(); await g.next();
        const thenable = { then(res) { log.push("then"); res("T"); } };
        out.push("a4=" + JSON.stringify(await g.return(thenable)) + ":" + log.join(","));
        log.length = 0;
        g = ag4();
        out.push("a5=" + JSON.stringify(await g.return(7)) + ":" + log.join(","));
        log.length = 0;
        g = ag6(); await g.next();
        out.push("a6=" + JSON.stringify(await g.return(8)) + ":" + log.join(","));
        log.length = 0;
        g = ag7(); await g.next();
        out.push("a7=" + JSON.stringify(await g.return(9)) + JSON.stringify(await g.next()) + ":" + log.join(","));
        log.length = 0;
        g = agYieldFin();
        out.push("ayf=" + JSON.stringify(await g.next()) + JSON.stringify(await g.return(9)) + JSON.stringify(await g.next()) + JSON.stringify(await g.next()));
        log.length = 0;
        let s = sg1();
        out.push("s1=" + JSON.stringify(s.next()) + JSON.stringify(s.return(42)) + JSON.stringify(s.next()) + ":" + log.join(","));
        log.length = 0;
        s = sg2(); s.next();
        out.push("s2=" + JSON.stringify(s.return(5)) + JSON.stringify(s.next()) + ":" + log.join(","));
        log.length = 0;
        s = sg3(); s.next();
        try { out.push("s3=" + JSON.stringify(s.return(5))); }
        catch (e) { out.push("s3=rej:" + e.message + ":" + log.join(",")); }
        log.length = 0;
        s = sg4();
        out.push("s4=" + JSON.stringify(s.return(7)) + ":" + log.join(","));
        log.length = 0;
        s = sg5(); s.next();
        out.push("s5=" + JSON.stringify(s.return(9)) + JSON.stringify(s.next()) + ":" + log.join(","));
        log.length = 0;
        s = outerGen(); s.next();
        out.push("s6=" + JSON.stringify(s.return(11)) + ":" + log.join(","));
        log.length = 0;
        s = sgYieldFin();
        out.push("syf=" + JSON.stringify(s.next()) + JSON.stringify(s.return(9)) + JSON.stringify(s.next()) + JSON.stringify(s.next()));
        globalThis.__out = out.join("|");
        "#,
    );
    assert_eq!(
        out,
        [
            "a1={\"value\":1,\"done\":false}{\"value\":42,\"done\":true}{\"done\":true}:fin-start,fin-end",
            "a2={\"value\":99,\"done\":true}{\"done\":true}:fin",
            "a3=rej:finerr:fin",
            "a4={\"value\":\"T\",\"done\":true}:then,fin",
            "a5={\"value\":7,\"done\":true}:",
            "a6={\"value\":8,\"done\":true}:inner,outer",
            "a7={\"value\":9,\"done\":true}{\"done\":true}:fin",
            "ayf={\"value\":1,\"done\":false}{\"value\":2,\"done\":false}{\"value\":9,\"done\":true}{\"done\":true}",
            "s1={\"value\":1,\"done\":false}{\"value\":42,\"done\":true}{\"done\":true}:fin",
            "s2={\"value\":99,\"done\":true}{\"done\":true}:fin",
            "s3=rej:finerr:fin",
            "s4={\"value\":7,\"done\":true}:",
            "s5={\"value\":9,\"done\":true}{\"done\":true}:fin",
            "s6={\"value\":11,\"done\":true}:innerfin,outerfin",
            "syf={\"value\":1,\"done\":false}{\"value\":2,\"done\":false}{\"value\":9,\"done\":true}{\"done\":true}",
        ]
        .join("|")
    );
}

#[test]
fn for_let_per_iteration_freshness() {
    let mut rt = make_rt(false);
    let realm = rt.default_realm();
    let out = eval_string(
        &mut rt,
        realm,
        r#"
        const out = [];
        {
            const f = [];
            for (let i = 0; i < 3; i++) f.push(() => i);
            out.push("basic=" + f.map((x) => x()).join(","));
        }
        {
            const f = [];
            for (let i = 0; i < 5; i++) {
                if (i === 1) continue;
                f.push(() => i);
                if (i === 3) break;
            }
            out.push("cb=" + f.map((x) => x()).join(","));
        }
        {
            const f = [];
            outer: for (let i = 0; i < 3; i++) {
                for (let j = 0; j < 3; j++) {
                    if (j === 1) continue outer;
                    f.push(() => i + ":" + j);
                }
            }
            out.push("label=" + f.map((x) => x()).join(","));
        }
        {
            const f = [];
            for (let i = 0; i < 3; i++) {
                f.push(() => i);
                if (i === 1) i = 10;
            }
            out.push("mut=" + f.map((x) => x()).join(","));
        }
        {
            const f = [];
            for (let i = 0; i < 3; f.push(() => i), i++) {}
            out.push("upd=" + f.map((x) => x()).join(","));
        }
        {
            const f = [];
            for (let i = 0; (f.push(() => i), i < 2); i++) {
                if (i === 0) i = 1;
            }
            out.push("test=" + f.map((x) => x()).join(","));
        }
        {
            const f = [];
            for (let i = (f.push(() => i), 0); i < 3; i++) {}
            out.push("init=" + f.map((x) => x()).join(","));
        }
        {
            const f = [];
            for (let [i] = [0]; i < 3; i++) f.push(() => i);
            out.push("dest=" + f.map((x) => x()).join(","));
        }
        {
            const f = [];
            for (let { a: i, b: j } = { a: 0, b: 10 }; i < 2; i++, j++) f.push(() => i + ":" + j);
            out.push("multi=" + f.map((x) => x()).join(","));
        }
        {
            const f = [];
            for (let x of [1, 2, 3]) { if (x === 2) continue; f.push(() => x); }
            out.push("of=" + f.map((x) => x()).join(","));
        }
        {
            const f = [];
            for (let [x] of [[1], [2], [3]]) { if (x === 2) continue; f.push(() => x); }
            out.push("ofdest=" + f.map((x) => x()).join(","));
        }
        {
            const f = [];
            for (let k in { a: 1, b: 2, c: 3 }) { if (k === "b") continue; f.push(() => k); }
            out.push("in=" + f.map((x) => x()).join(","));
        }
        {
            const f = [];
            for (let i = 0; i < 2; i++) {
                const mk = (j) => () => i + ":" + j;
                f.push(mk(i * 10));
            }
            out.push("nest=" + f.map((x) => x()).join(","));
        }
        {
            const f = [];
            for (var i = 0; i < 3; i++) f.push(() => i);
            out.push("var=" + f.map((x) => x()).join(","));
        }
        {
            const f = [];
            for (const x of [1, 2, 3]) f.push(() => x);
            out.push("const=" + f.map((x) => x()).join(","));
        }
        {
            const f = [];
            let i = 100;
            for (let i = 0; i < 2; i++) {}
            f.push(() => i);
            out.push("shadow=" + f.map((x) => x()).join(","));
        }
        out.join("|");
        "#,
    );
    assert_eq!(
        out,
        [
            "basic=0,1,2",
            "cb=0,2,3",
            "label=0:0,1:0,2:0",
            "mut=0,10",
            "upd=1,2,3",
            "test=1,2",
            "init=0",
            "dest=0,1,2",
            "multi=0:10,1:11",
            "of=1,3",
            "ofdest=1,3",
            "in=a,c",
            "nest=0:0,1:10",
            "var=3,3,3",
            "const=1,2,3",
            "shadow=100",
        ]
        .join("|")
    );
}

#[test]
fn async_generator_parameters_timing_tdz_rest_and_length() {
    let mut rt = make_rt(false);
    let realm = rt.default_realm();
    let out = run_async_out(
        &mut rt,
        realm,
        r#"
        const out = [];
        let syncThrow = false;
        let ap;
        let called = 0;
        let acalled = 0;
        let badSyncThrow = false;
        let tdzSyncThrow = false;
        function l1(a, b) {}
        function l2(a, b = 1, c) {}
        function l3(a, ...r) {}
        function l4({ a }, [b], c = 1) {}
        const l5 = (a, b = 2, ...r) => {};
        async function l6(a, b = 2, ...r) {}
        function* l7(a, b = 2, ...r) {}
        async function* l8(a, b = 2, ...r) {}
        out.push("len=" + [l1.length, l2.length, l3.length, l4.length, l5.length, l6.length, l7.length, l8.length].join(","));

        function check(name, fn) {
            try { out.push(name + "=" + String(fn())); }
            catch (e) { out.push(name + "=throw:" + e.name); }
        }
        check("self", () => { function f(a = a) {} return f(); });
        check("later", () => { function f(a = b, b = 1) {} return f(); });
        check("laterArg", () => { function f(a = b, b = 1) {} return f(undefined, 2); });
        check("earlier", () => { function f(a = 1, b = a + 1) { return b; } return f(); });
        check("destrSelf", () => { function f({ a = b, b = 1 } = {}) {} return f(); });
        check("destrLater", () => { function f({ a } = { a: b }, b = 2) {} return f(); });
        check("restRef", () => { function f(a = rest, ...rest) {} return f(); });
        check("rest", () => { function f(a, ...rest) { return a + ":" + rest.join(","); } return f(1, 2, 3); });
        check("destrDefault", () => { function f({ a = 5, b = 6 } = {}) { return a + b; } return f({ a: 1 }); });
        check("defaultThis", () => { function f(a = this.x) { return a; } return f.call({ x: 7 }); });
        check("defaultArgs", () => { function f(a = arguments[1]) { return a; } return f(undefined, 9); });
        check("arrowTDZ", () => { const f = (a = b, b = 2) => a; return f(); });
        check("arrowDefault", () => { const f = (a, b = 2) => a + b; return f(3); });
        check("restDestr", () => { function f(...[a, b]) { return a + b; } return f(1, 2); });
        check("fnName", () => { function f(a = function () {}) { return a.name; } return f(); });
        check("paramBodyVar", () => { function f(a = 1) { var a = 2; return a; } return f(); });
        check("paramBodyVar2", () => { function f(a = b) { var b = 1; return a; } return f(); });

        async function af(a = missingVar) { return a; }
        try { ap = af(); } catch (e) { syncThrow = true; }
        out.push("asyncParamSyncThrow=" + syncThrow);

        function* sg(a = (called++, "d")) { yield a; }
        const s = sg();
        out.push("sgCallTiming=" + called);
        out.push("sgVal=" + s.next().value);

        async function* ag(a = (acalled++, "ad"), ...rest) { yield a; yield rest.join(","); }
        const g = ag();
        out.push("agCallTiming=" + acalled);
        const r1 = await g.next();
        const r2 = await g.next();
        out.push("ag1=" + r1.value + ":" + r1.done + "|ag2=" + r2.value + ":" + r2.done);

        async function* bad(a = missingVar) { yield a; }
        try { bad(); } catch (e) { badSyncThrow = e.name === "ReferenceError"; }
        out.push("badSyncThrow=" + badSyncThrow);

        async function* tdz(a = a) { yield a; }
        try { tdz(); } catch (e) { tdzSyncThrow = e.name === "ReferenceError"; }
        out.push("tdzSyncThrow=" + tdzSyncThrow);
        out.push("agLen=" + ag.length + ":" + l8.length);
        await ap.then(() => out.push("asyncParamOk"), (e) => out.push("asyncParamRej=" + e.name));
        globalThis.__out = out.join("|");
        "#,
    );
    assert_eq!(
        out,
        [
            "len=2,1,1,2,1,1,1,1",
            "self=throw:ReferenceError",
            "later=throw:ReferenceError",
            "laterArg=throw:ReferenceError",
            "earlier=2",
            "destrSelf=throw:ReferenceError",
            "destrLater=throw:ReferenceError",
            "restRef=throw:ReferenceError",
            "rest=1:2,3",
            "destrDefault=7",
            "defaultThis=7",
            "defaultArgs=9",
            "arrowTDZ=throw:ReferenceError",
            "arrowDefault=5",
            "restDestr=3",
            "fnName=a",
            "paramBodyVar=2",
            "paramBodyVar2=throw:ReferenceError",
            "asyncParamSyncThrow=false",
            "sgCallTiming=1",
            "sgVal=d",
            "agCallTiming=1",
            "ag1=ad:false|ag2=:false",
            "badSyncThrow=true",
            "tdzSyncThrow=true",
            "agLen=0:1",
            "asyncParamRej=ReferenceError",
        ]
        .join("|")
    );
}

#[test]
fn async_from_sync_iterator_semantics_and_tick_ordering() {
    let mut rt = make_rt(true);
    let realm = rt.default_realm();
    let out = run_async_out(
        &mut rt,
        realm,
        r#"
        const log = [];
        const out = [];
        const syncIterable = {
            [Symbol.iterator]() {
                let i = 0;
                log.push("iter");
                return {
                    next(v) { log.push("next:" + JSON.stringify(v)); return { value: Promise.resolve(i++ * 10), done: i > 2 }; },
                    return(v) { log.push("return:" + JSON.stringify(v)); return { value: "R" + v, done: true }; },
                    throw(v) { log.push("throw:" + JSON.stringify(v)); return { value: "T" + v, done: false }; },
                };
            },
        };
        const tickIterable = {
            [Symbol.iterator]() {
                return {
                    next() { log.push("next"); return { value: Promise.resolve("v"), done: false }; },
                    return() { log.push("ret"); return { done: true }; },
                };
            },
        };
        const both = {
            [Symbol.asyncIterator]() {
                log.push("async");
                return { next() { return Promise.resolve({ value: "A", done: false }); } };
            },
            [Symbol.iterator]() {
                log.push("sync");
                return { next() { return { value: "S", done: false }; } };
            },
        };
        const syncNullAsync = {
            [Symbol.asyncIterator]: null,
            [Symbol.iterator]() {
                log.push("snull");
                return { next() { return { value: 1, done: false }; } };
            },
        };
        const syncNoReturn = {
            [Symbol.iterator]() {
                return { next() { return { value: 1, done: false }; } };
            },
        };
        const syncNextThrows = {
            [Symbol.iterator]() { return { next() { throw new Error("nextfail"); } }; },
        };
        const syncBadResult = {
            [Symbol.iterator]() { return { next() { return 42; } }; },
        };
        const syncValueReject = {
            [Symbol.iterator]() {
                return {
                    next() { return { value: Promise.reject("vrej"), done: false }; },
                    return() { log.push("closed"); return {}; },
                };
            },
        };
        const syncNoThrow = {
            [Symbol.iterator]() {
                return {
                    next() { log.push("nthrow.next"); return { value: 1, done: false }; },
                    return() { log.push("nthrow.return"); return { done: true }; },
                };
            },
        };
        async function* syncDelegate() {
            const r = yield* syncIterable;
            yield "after:" + r;
        }
        async function* syncDelegateThrowMissing() {
            try { yield* syncNoThrow; } catch (e) { yield "caught:" + e.name; }
        }

        for await (const x of syncIterable) {
            log.push("body:" + x);
            if (x === 10) break;
        }
        out.push("forawait=" + log.join(","));
        log.length = 0;

        let it = syncDelegate();
        out.push("y1=" + JSON.stringify(await it.next()) + JSON.stringify(await it.next(7)) + JSON.stringify(await it.next(8)) + JSON.stringify(await it.next(9)));
        log.length = 0;
        it = syncDelegate();
        await it.next();
        out.push("yret=" + JSON.stringify(await it.return(5)) + ":" + log.join(","));
        log.length = 0;
        it = syncDelegate();
        await it.next();
        out.push("ythrow=" + JSON.stringify(await it.throw("err")) + ":" + log.join(","));
        log.length = 0;
        it = syncDelegateThrowMissing();
        out.push("ymissing=" + JSON.stringify(await it.next()) + JSON.stringify(await it.throw("x")) + ":" + log.join(","));
        log.length = 0;

        try { for await (const x of syncNextThrows) {} }
        catch (e) { log.push("caught:" + e.message); }
        try { for await (const x of syncBadResult) {} }
        catch (e) { log.push("badres:" + e.name); }
        out.push("errors=" + log.join(","));
        log.length = 0;

        try { for await (const x of syncValueReject) {} }
        catch (e) { log.push("rej:" + e); }
        out.push("valueReject=" + log.join(","));
        log.length = 0;

        for await (const x of both) { log.push("v:" + x); break; }
        out.push("prefer=" + log.join(","));
        log.length = 0;
        for await (const x of syncNullAsync) { log.push("v:" + x); break; }
        out.push("nullAsync=" + log.join(","));
        log.length = 0;
        try { for await (const x of { [Symbol.asyncIterator]: 42 }) {} }
        catch (e) { out.push("badAsync=" + e.name); }
        for await (const x of syncNoReturn) { log.push("sbody" + x); break; }
        out.push("noReturn=" + log.join(","));
        log.length = 0;

        const tickRun = (async () => {
            for await (const x of tickIterable) {
                log.push("body:" + x);
                break;
            }
            log.push("done");
        })();
        log.push("sync");
        await Promise.resolve();
        log.push("t1");
        await tickRun;
        const nextBeforeSync = log.indexOf("next") < log.indexOf("sync");
        const syncBeforeBody = log.indexOf("sync") < log.indexOf("body:v");
        const tickBeforeBody = log.indexOf("t1") < log.indexOf("body:v");
        const retBeforeDone = log.indexOf("ret") < log.indexOf("done");
        out.push("ticks=" + nextBeforeSync + ":" + syncBeforeBody + ":" + tickBeforeBody + ":" + retBeforeDone + ":" + log.join(","));
        globalThis.__out = out.join("|");
        "#,
    );
    assert_eq!(
        out,
        [
            "forawait=iter,next:undefined,body:0,next:undefined,body:10,return:undefined",
            "y1={\"value\":0,\"done\":false}{\"value\":10,\"done\":false}{\"value\":\"after:20\",\"done\":false}{\"done\":true}",
            "yret={\"value\":\"R5\",\"done\":true}:iter,next:undefined,return:5",
            "ythrow={\"value\":\"Terr\",\"done\":false}:iter,next:undefined,throw:\"err\"",
            "ymissing={\"value\":1,\"done\":false}{\"value\":\"caught:TypeError\",\"done\":false}:nthrow.next,nthrow.return",
            "errors=caught:nextfail,badres:TypeError",
            "valueReject=closed,rej:vrej",
            "prefer=async,v:A",
            "nullAsync=snull,v:1",
            "badAsync=TypeError",
            "noReturn=sbody1",
            "ticks=true:true:true:true:next,sync,t1,body:v,ret,done",
        ]
        .join("|")
    );
}
