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
fn promise_subclass_constructor_prototype_and_species() {
    let mut rt = make_rt(false);
    let realm = rt.default_realm();
    let out = run_async_out(
        &mut rt,
        realm,
        r#"
        const out = [];
        const log = [];
        class MyPromise extends Promise {}
        class Extra extends Promise {
            constructor(exec) { super(exec); this.extra = 7; }
        }
        class Override extends Promise {
            static get [Symbol.species]() { log.push("species"); return Promise; }
        }
        class Track extends Promise {
            constructor(exec) { super(exec); log.push("ctor"); }
            static get [Symbol.species]() { log.push("species"); return Track; }
        }
        const p = new MyPromise((res) => res(1));
        out.push("proto=" + (Object.getPrototypeOf(p) === MyPromise.prototype) + ":" + (p instanceof MyPromise) + ":" + (p instanceof Promise) + ":" + (p.constructor === MyPromise));
        out.push("tag=" + Object.prototype.toString.call(p));
        out.push("val=" + (await p));
        const ex = new Extra((res) => res(2));
        out.push("extra=" + ex.extra + ":" + (ex instanceof Extra) + ":" + (await ex));
        out.push("species=" + (Promise[Symbol.species] === Promise) + ":" + (MyPromise[Symbol.species] === MyPromise));
        const sd = Object.getOwnPropertyDescriptor(Promise, Symbol.species);
        out.push("speciesdesc=" + (typeof sd.get) + ":" + sd.set + ":" + sd.enumerable + ":" + sd.configurable);
        const thenP = p.then((v) => v + 1);
        const catchP = Promise.reject.call(MyPromise, "x").catch((e) => "c:" + e);
        const finallyP = p.finally(() => { log.push("fin"); return Promise.resolve(); });
        out.push("then=" + (thenP instanceof MyPromise) + ":" + (await thenP));
        out.push("catch=" + (catchP instanceof MyPromise) + ":" + (await catchP));
        out.push("finally=" + (finallyP instanceof MyPromise) + ":" + (await finallyP) + ":" + log.join(","));
        log.length = 0;
        const op = Promise.resolve.call(Override, 3);
        const oThen = op.then((v) => v * 2);
        const oFinally = op.finally(() => 9);
        out.push("override=" + (op instanceof Override) + ":" + (oThen instanceof Override) + ":" + (oThen instanceof Promise) + ":" + (oFinally instanceof Promise) + ":" + (await oThen) + ":" + (await oFinally));
        log.length = 0;
        const tp = Promise.resolve.call(Track, 4);
        const tt = tp.then((v) => v + 1);
        const tf = tp.finally(() => 8);
        out.push("track=" + (tt instanceof Track) + ":" + (tf instanceof Track) + ":" + (await tt) + ":" + (await tf) + ":" + log.includes("species") + ":" + log.includes("ctor"));
        globalThis.__out = out.join("|");
        "#,
    );
    assert_eq!(
        out,
        [
            "proto=true:true:true:true",
            "tag=[object Promise]",
            "val=1",
            "extra=7:true:2",
            "species=true:true",
            "speciesdesc=function:undefined:false:true",
            "then=true:2",
            "catch=true:c:x",
            "finally=true:1:fin",
            "override=true:false:true:true:6:3",
            "track=true:true:5:4:true:true",
        ]
        .join("|")
    );
}

#[test]
fn promise_static_methods_use_constructor_and_capability() {
    let mut rt = make_rt(false);
    let realm = rt.default_realm();
    let out = run_async_out(
        &mut rt,
        realm,
        r#"
        const out = [];
        class MyPromise extends Promise {}
        const mp = new MyPromise((res) => res(10));
        out.push("resolveIdentity=" + (Promise.resolve.call(MyPromise, mp) === mp));
        const wrapped = Promise.resolve.call(MyPromise, Promise.resolve(20));
        out.push("resolveWrap=" + (wrapped instanceof MyPromise) + ":" + (wrapped !== Promise.resolve(20)) + ":" + (await wrapped));
        const wrappedIntrinsic = Promise.resolve.call(Promise, mp);
        out.push("resolveIntrinsicWrap=" + (wrappedIntrinsic instanceof Promise) + ":" + (wrappedIntrinsic !== mp) + ":" + (await wrappedIntrinsic));
        const rp = Promise.reject.call(MyPromise, "err");
        out.push("reject=" + (rp instanceof MyPromise) + ":" + await rp.then(() => "ok", (e) => "rej:" + e));
        const all = Promise.all.call(MyPromise, [1, Promise.resolve(2), 3]);
        out.push("all=" + (all instanceof MyPromise) + ":" + (await all).join(","));
        const allEmpty = Promise.all.call(MyPromise, []);
        out.push("allEmpty=" + (allEmpty instanceof MyPromise) + ":" + (await allEmpty).length);
        const allSettled = Promise.allSettled.call(MyPromise, [Promise.resolve(1), Promise.reject("r")]);
        const asv = await allSettled;
        out.push("allSettled=" + (allSettled instanceof MyPromise) + ":" + asv[0].status + ":" + asv[1].status + ":" + asv[1].reason);
        const race = Promise.race.call(MyPromise, [Promise.resolve("w"), new Promise(() => {})]);
        out.push("race=" + (race instanceof MyPromise) + ":" + (await race));
        const any = Promise.any.call(MyPromise, [Promise.reject("a"), Promise.resolve("b")]);
        out.push("any=" + (any instanceof MyPromise) + ":" + (await any));
        const anyFail = Promise.any.call(MyPromise, [Promise.reject("a"), Promise.reject("b")]);
        out.push("anyFail=" + (anyFail instanceof MyPromise) + ":" + await anyFail.then(() => "ok", (e) => e.name + ":" + e.errors.join(",")));
        const raceRej = Promise.race.call(MyPromise, [Promise.reject("rr")]);
        out.push("raceRej=" + (raceRej instanceof MyPromise) + ":" + await raceRej.then(() => "ok", (e) => "rej:" + e));
        const allBad = Promise.all.call(MyPromise, 42);
        out.push("allBad=" + (allBad instanceof MyPromise) + ":" + await allBad.then(() => "ok", (e) => "rej:" + e.name));
        const wr = Promise.withResolvers.call(MyPromise);
        out.push("withResolvers=" + (wr.promise instanceof MyPromise) + ":" + (typeof wr.resolve) + ":" + (typeof wr.reject));
        wr.resolve(42);
        out.push("wrVal=" + (await wr.promise));
        const tr = Promise.try.call(MyPromise, (a, b) => a + b, 2, 3);
        out.push("try=" + (tr instanceof MyPromise) + ":" + (await tr));
        const trErr = Promise.try.call(MyPromise, () => { throw new Error("tryfail"); });
        out.push("tryErr=" + (trErr instanceof MyPromise) + ":" + await trErr.then(() => "ok", (e) => "rej:" + e.message));
        const trNonCall = Promise.try.call(MyPromise, 42);
        out.push("tryNonCall=" + (trNonCall instanceof MyPromise) + ":" + await trNonCall.then(() => "ok", (e) => "rej:" + e.name));
        globalThis.__out = out.join("|");
        "#,
    );
    assert_eq!(
        out,
        [
            "resolveIdentity=true",
            "resolveWrap=true:true:20",
            "resolveIntrinsicWrap=true:true:10",
            "reject=true:rej:err",
            "all=true:1,2,3",
            "allEmpty=true:0",
            "allSettled=true:fulfilled:rejected:r",
            "race=true:w",
            "any=true:b",
            "anyFail=true:AggregateError:a,b",
            "raceRej=true:rej:rr",
            "allBad=true:rej:TypeError",
            "withResolvers=true:function:function",
            "wrVal=42",
            "try=true:5",
            "tryErr=true:rej:tryfail",
            "tryNonCall=true:rej:TypeError",
        ]
        .join("|")
    );
}

#[test]
fn promise_custom_capability_and_errors() {
    let mut rt = make_rt(false);
    let realm = rt.default_realm();
    let out = run_async_out(
        &mut rt,
        realm,
        r#"
        const out = [];
        const calls = [];
        const capObj = { custom: true };
        function Cap(exec) {
            exec(function (v) { calls.push("res:" + v); }, function (r) { calls.push("rej:" + r); });
            return capObj;
        }
        Cap[Symbol.species] = Cap;
        function CapReject(exec) {
            exec(function (v) { calls.push("res:" + v); }, function (r) { calls.push("rej:" + r); });
            return { custom: "rej" };
        }
        CapReject[Symbol.species] = CapReject;
        const p = new Promise((res) => res(3));
        Object.defineProperty(p, "constructor", { value: Cap });
        const capResult = p.then((x) => x + 1);
        out.push("cap=" + (capResult === capObj));
        await Promise.resolve(); await Promise.resolve();
        out.push("capCalls=" + calls.join(","));
        calls.length = 0;
        const p2 = Promise.reject("e");
        Object.defineProperty(p2, "constructor", { value: CapReject });
        const capRej = p2.then((x) => x);
        out.push("capRej=" + (capRej.custom === "rej"));
        await Promise.resolve(); await Promise.resolve();
        out.push("capRejCalls=" + calls.join(","));
        calls.length = 0;
        const capObj2 = {};
        function CapFinally(exec) {
            exec(function (v) { calls.push("res:" + v); }, function (r) { calls.push("rej:" + (r && r.name ? r.name : r)); });
            return capObj2;
        }
        CapFinally[Symbol.species] = CapFinally;
        const p3 = new Promise((res) => res(1));
        Object.defineProperty(p3, "constructor", { value: CapFinally });
        const fin = p3.finally(() => 5);
        out.push("capFin=" + (fin === capObj2));
        await Promise.resolve(); await Promise.resolve(); await Promise.resolve();
        out.push("capFinCalls=" + calls.join(","));

        function Twice(exec) { exec(() => {}, () => {}); exec(() => {}, () => {}); }
        try { Promise.resolve.call(Twice, 1); out.push("twice=noerr"); }
        catch (e) { out.push("twice=" + e.name); }
        function NoExec() {}
        try { Promise.resolve.call(NoExec, 1); out.push("noexec=noerr"); }
        catch (e) { out.push("noexec=" + e.name); }
        function NonCall(exec) { exec(1, 2); }
        try { Promise.resolve.call(NonCall, 1); out.push("noncall=noerr"); }
        catch (e) { out.push("noncall=" + e.name); }
        function ThrowCtor() { throw new Error("ctorfail"); }
        try { Promise.resolve.call(ThrowCtor, 1); out.push("throwctor=noerr"); }
        catch (e) { out.push("throwctor=" + e.message); }
        class BadSpecies extends Promise {}
        const bs = new BadSpecies((res) => res(1));
        Object.defineProperty(bs, "constructor", { value: { [Symbol.species]: 42 } });
        try { bs.then((x) => x); out.push("badSpecies=noerr"); }
        catch (e) { out.push("badSpecies=" + e.name); }
        const badCtor = new BadSpecies((res) => res(1));
        Object.defineProperty(badCtor, "constructor", { value: 7 });
        try { badCtor.then((x) => x); out.push("badCtor=noerr"); }
        catch (e) { out.push("badCtor=" + e.name); }
        const undefCtor = new BadSpecies((res) => res(1));
        Object.defineProperty(undefCtor, "constructor", { value: undefined });
        const uc = undefCtor.then((x) => x);
        out.push("undefCtor=" + (uc instanceof Promise) + ":" + (await uc));
        try { Promise.prototype.then.call({}, () => {}); out.push("badThis=noerr"); }
        catch (e) { out.push("badThis=" + e.name); }
        // Promise.prototype.finally works with a generic thenable.
        const thenable = {
            then(onF, onR) {
                out.push("thenable.then=" + (typeof onF) + ":" + (typeof onR));
                return "returned";
            },
        };
        const generic = Promise.prototype.finally.call(thenable, () => 1);
        out.push("genericFinally=" + generic);
        globalThis.__out = out.join("|");
        "#,
    );
    assert_eq!(
        out,
        [
            "cap=true",
            "capCalls=res:4",
            "capRej=true",
            "capRejCalls=rej:e",
            "capFin=true",
            "capFinCalls=res:5,rej:TypeError",
            "twice=TypeError",
            "noexec=TypeError",
            "noncall=TypeError",
            "throwctor=ctorfail",
            "badSpecies=TypeError",
            "badCtor=TypeError",
            "undefCtor=true:1",
            "badThis=TypeError",
            "thenable.then=function:function",
            "genericFinally=returned",
        ]
        .join("|")
    );
}

#[test]
fn promise_subclass_and_capability_survive_stress_gc() {
    let mut rt = make_rt(true);
    let realm = rt.default_realm();
    let out = run_async_out(
        &mut rt,
        realm,
        r#"
        const out = [];
        class Sub extends Promise {
            constructor(exec) { super(exec); this.tag = "sub"; }
        }
        const p = new Sub((res) => res(2));
        const t = p.then((v) => v * 3).finally(() => Promise.resolve());
        const c = Promise.reject.call(Sub, "x").catch((e) => "c:" + e);
        const all = Promise.all.call(Sub, [Promise.resolve(1), Promise.resolve(2)]);
        const race = Promise.race.call(Sub, [Promise.resolve("w"), new Promise(() => {})]);
        const wr = Promise.withResolvers.call(Sub);
        wr.resolve(9);
        const tr = Promise.try.call(Sub, () => 11);
        out.push("p=" + p.tag + ":" + (p instanceof Sub) + ":" + (await p));
        out.push("t=" + (t instanceof Sub) + ":" + (await t));
        out.push("c=" + (c instanceof Sub) + ":" + (await c));
        out.push("all=" + (all instanceof Sub) + ":" + (await all).join(","));
        out.push("race=" + (race instanceof Sub) + ":" + (await race));
        out.push("wr=" + (wr.promise instanceof Sub) + ":" + (await wr.promise));
        out.push("try=" + (tr instanceof Sub) + ":" + (await tr));
        globalThis.__out = out.join("|");
        "#,
    );
    assert_eq!(
        out,
        [
            "p=sub:true:2",
            "t=true:6",
            "c=true:c:x",
            "all=true:1,2",
            "race=true:w",
            "wr=true:9",
            "try=true:11",
        ]
        .join("|")
    );
}

#[test]
fn for_await_tick_ordering_matches_spec_and_sync_fallback() {
    let mut rt = make_rt(false);
    let realm = rt.default_realm();
    let out = run_async_out(
        &mut rt,
        realm,
        r#"
        const log = [];
        const asyncIter = {
            [Symbol.asyncIterator]() {
                return {
                    next() { log.push("anext"); return Promise.resolve({ value: Promise.resolve("v"), done: false }); },
                    return() { log.push("aret"); return Promise.resolve({ done: true }); },
                };
            },
        };
        const syncIter = {
            [Symbol.iterator]() {
                return {
                    next() { log.push("snext"); return { value: Promise.resolve("w"), done: false }; },
                    return() { log.push("sret"); return { done: true }; },
                };
            },
        };
        const runAsync = (async () => {
            for await (const v of asyncIter) {
                log.push("abody:" + v + ":" + (v instanceof Promise));
                break;
            }
            log.push("adone");
        })();
        log.push("sync1");
        await Promise.resolve(); log.push("t1");
        await Promise.resolve(); log.push("t2");
        await runAsync;
        const runSync = (async () => {
            for await (const v of syncIter) {
                log.push("sbody:" + v);
                break;
            }
            log.push("sdone");
        })();
        log.push("sync2");
        await Promise.resolve(); log.push("t3");
        await Promise.resolve(); log.push("t4");
        await runSync;
        globalThis.__out = log.join(",");
        "#,
    );
    assert_eq!(
        out,
        "anext,sync1,abody:[object Promise]:true,aret,t1,adone,t2,snext,sync2,t3,sbody:w,sret,t4,sdone"
    );
}

#[test]
fn open_upvalues_sync_across_await_and_generator_yield() {
    let mut rt = make_rt(false);
    let realm = rt.default_realm();
    let out = run_async_out(
        &mut rt,
        realm,
        r#"
        const out = [];
        let x = 0;
        function set(v) { x = v; }
        await Promise.resolve();
        set(5);
        out.push("hoisted=" + x);

        async function f() {
            let a = 0;
            const inc = () => { a++; };
            const get = () => a;
            await Promise.resolve();
            inc();
            const first = a;
            a = 10;
            return first + ":" + get() + ":" + a;
        }
        out.push("basic=" + await f());

        let inc2;
        let release;
        const gate = new Promise((r) => { release = r; });
        async function g() {
            let b = 0;
            inc2 = () => { b++; };
            await gate;
            return b;
        }
        const gp = g();
        inc2();
        inc2();
        release();
        out.push("suspendedMut=" + await gp);

        async function h() {
            let c = 1;
            const inc = () => { c += 2; };
            await Promise.resolve();
            inc();
            const d = () => c;
            c += 5;
            await Promise.resolve();
            inc();
            return c + ":" + d();
        }
        out.push("twice=" + await h());

        async function* ag() {
            let v = 0;
            const bump = () => { v++; };
            await Promise.resolve();
            bump();
            yield v;
            bump();
            yield v;
        }
        const agVals = [];
        for await (const v of ag()) agVals.push(v);
        out.push("ag=" + agVals.join(","));

        function* sg() {
            let v = 0;
            const bump = () => { v++; };
            bump();
            yield v;
            bump();
            yield v;
        }
        out.push("sg=" + [...sg()].join(","));

        let bumpOuter;
        function* sg2() {
            let y = 0;
            bumpOuter = () => { y += 10; };
            yield y;
            return y;
        }
        const sg2it = sg2();
        const y1 = sg2it.next();
        bumpOuter();
        const y2 = sg2it.next();
        out.push("sg2=" + y1.value + ":" + y2.value);
        globalThis.__out = out.join("|");
        "#,
    );
    assert_eq!(
        out,
        "hoisted=5|basic=1:10:10|suspendedMut=2|twice=10:10|ag=1,2|sg=1,2|sg2=0:10"
    );
}
