use js_vm::{BufferHostHooks, JsValue, RealmId, Runtime};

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

fn run_async_out(rt: &mut Runtime, realm: RealmId, body: &str) -> String {
    eval_value(rt, realm, &format!("globalThis.__out = [];\n{body}"));
    rt.drain_microtasks(realm).expect("drain failed");
    eval_string(rt, realm, "globalThis.__out.sort().join('|')")
}

#[test]
fn thenable_assimilation_and_guards() {
    let mut rt = make_rt();
    let realm = rt.default_realm();
    let out = run_async_out(
        &mut rt,
        realm,
        r#"
        const thenable = { then(resolve) { resolve("thenable42"); } };
        Promise.resolve(thenable).then((v) => __out.push("resolve:" + v));

        new Promise((resolve) => resolve({ then(res) { res("ctor"); } })).then((v) => {
            __out.push("ctor:" + v);
        });

        new Promise((resolve) => {
            resolve({ then(res) { res("slow"); } });
            throw new Error("ignored");
        }).then((v) => __out.push("execafter:" + v));

        Promise.resolve(7).then(() => ({ then(res) { res("chained"); } })).then((v) => {
            __out.push("chain:" + v);
        });

        async function asyncThenable() {
            return { then(res) { res("asyncval"); } };
        }
        asyncThenable().then((v) => __out.push("async:" + v));

        Promise.resolve({
            then(res) { res({ then(res2) { res2("nested"); } }); }
        }).then((v) => __out.push("nested:" + v));

        Promise.resolve({ then: 5 }).then((v) => {
            __out.push("nonthenable:" + (typeof v.then) + ":" + v.then);
        });

        let getterCalls = 0;
        const counted = {
            get then() {
                getterCalls += 1;
                return (res) => res("once");
            }
        };
        Promise.resolve(counted).then((v) => {
            __out.push("getter-calls:" + getterCalls + ":" + v);
        });

        const selfThenable = {
            tag: "self",
            then(res) { res(this.tag); }
        };
        Promise.resolve(selfThenable).then((v) => __out.push("this:" + v));

        Promise.resolve({ then(res) { res("first"); res("second"); } }).then((v) => {
            __out.push("twice:" + v);
        }, (e) => __out.push("twice-rej:" + e));

        new Promise((res, rej) => {
            res("newfirst");
            res("newsecond");
            rej("newrej");
        }).then((v) => __out.push("newtwice:" + v));

        Promise.resolve({ then(_res, rej) { rej("r1"); rej("r2"); } }).catch((e) => {
            __out.push("rejfirst:" + e);
        });

        Promise.resolve({ then() { throw new Error("thenboom"); } }).catch((e) => {
            __out.push("thenthrow:" + e.message);
        });

        Promise.resolve({ then(res) { res("ok"); throw new Error("after"); } }).then((v) => {
            __out.push("throwafter:" + v);
        });

        Promise.resolve({ then(_res, rej) { rej("rj"); throw new Error("after"); } }).catch((e) => {
            __out.push("rejthrow:" + e);
        });

        Promise.resolve({ get then() { throw new Error("getboom"); } }).catch((e) => {
            __out.push("getter:" + e.message);
        });

        let selfResolve;
        const selfPromise = new Promise((resolve) => { selfResolve = resolve; });
        selfResolve(selfPromise);
        selfPromise.catch((e) => {
            __out.push("self:" + (e instanceof TypeError) + ":" + e.message.includes("Chaining cycle"));
        });

        new Promise(() => { throw new RangeError("execboom"); }).catch((e) => {
            __out.push("exec:" + (e instanceof RangeError) + ":" + e.message);
        });

        const samePromise = Promise.resolve(1);
        __out.push("identity:" + (Promise.resolve(samePromise) === samePromise));

        const rejectedThenable = { then(res) { res("assimilated"); } };
        Promise.reject(rejectedThenable).catch((e) => {
            __out.push("reject-no-assimilate:" + (e === rejectedThenable));
        });

        let noNew = false;
        try {
            Promise(() => {});
        } catch (e) {
            noNew = e instanceof TypeError;
        }
        __out.push("nonew:" + noNew);

        let badExecutor = false;
        try {
            new Promise(42);
        } catch (e) {
            badExecutor = e instanceof TypeError;
        }
        __out.push("badexec:" + badExecutor);

        class MyPromise extends Promise {
            constructor(executor) {
                super(executor);
            }
        }
        const sub = new MyPromise((resolve) => resolve("subval"));
        __out.push("subclass:" + (sub instanceof MyPromise) + ":" + (sub instanceof Promise));
        sub.then((v) => __out.push("subval:" + v));

        Promise.try(() => ({ then(res) { res("trythen"); } })).then((v) => {
            __out.push("try:" + v);
        });
        const wr = Promise.withResolvers();
        wr.resolve({ then(res) { res("wr"); } });
        wr.promise.then((v) => __out.push("withResolvers:" + v));
        "#,
    );
    assert_eq!(
        out,
        [
            "async:asyncval",
            "badexec:true",
            "chain:chained",
            "ctor:ctor",
            "exec:true:execboom",
            "execafter:slow",
            "getter-calls:1:once",
            "getter:getboom",
            "identity:true",
            "nested:nested",
            "newtwice:newfirst",
            "nonew:true",
            "nonthenable:number:5",
            "reject-no-assimilate:true",
            "rejfirst:r1",
            "rejthrow:rj",
            "resolve:thenable42",
            "self:true:true",
            "subclass:true:true",
            "subval:subval",
            "thenthrow:thenboom",
            "this:self",
            "throwafter:ok",
            "try:trythen",
            "twice:first",
            "withResolvers:wr",
        ]
        .join("|")
    );
}

#[test]
fn then_catch_pass_through_and_type_checks() {
    let mut rt = make_rt();
    let realm = rt.default_realm();
    let out = run_async_out(
        &mut rt,
        realm,
        r#"
        Promise.resolve("value").then(5).then((v) => __out.push("passFulfill:" + v));
        Promise.reject("reason").then((v) => "no", 7).catch((e) => __out.push("passReject:" + e));
        Promise.reject("caught").then(() => "no").catch((e) => __out.push("catch:" + e));
        Promise.resolve(1).then(() => { throw new RangeError("handler"); }).catch((e) => {
            __out.push("handlerthrow:" + (e instanceof RangeError) + ":" + e.message);
        });

        let cyclePromise;
        cyclePromise = Promise.resolve(1).then(() => cyclePromise);
        cyclePromise.catch((e) => __out.push("cycle:" + (e instanceof TypeError)));

        Promise.resolve(3).then((v) => v * 2).then((v) => __out.push("chainval:" + v));

        let badThen = false;
        try {
            Promise.prototype.then.call({}, () => {});
        } catch (e) {
            badThen = e instanceof TypeError;
        }
        __out.push("badthis:" + badThen);
        let badFinally = false;
        try {
            Promise.prototype.finally.call({}, () => {});
        } catch (e) {
            badFinally = e instanceof TypeError;
        }
        __out.push("badfinally:" + badFinally);
        "#,
    );
    assert_eq!(
        out,
        [
            "badfinally:true",
            "badthis:true",
            "catch:caught",
            "chainval:6",
            "cycle:true",
            "handlerthrow:true:handler",
            "passFulfill:value",
            "passReject:reason",
        ]
        .join("|")
    );
}

#[test]
fn finally_semantics_and_chaining() {
    let mut rt = make_rt();
    let realm = rt.default_realm();
    let out = run_async_out(
        &mut rt,
        realm,
        r#"
        Promise.resolve("value").finally(() => "ignored").then((v) => {
            __out.push("pass:" + v);
        });
        Promise.reject("reason").finally(() => 123).catch((e) => {
            __out.push("passRej:" + e);
        });
        Promise.resolve("v2").finally(function() {
            __out.push("args:" + arguments.length);
            return Promise.resolve("ignored");
        }).then((v) => __out.push("returnPromise:" + v));
        Promise.reject("r2").finally(() => Promise.resolve("ignored")).catch((e) => {
            __out.push("rejReturnPromise:" + e);
        });
        Promise.reject("rArgs").finally(function() {
            __out.push("rejArgs:" + arguments.length);
        }).catch(() => {});
        Promise.resolve("v3").finally(() => { throw new RangeError("finboom"); }).catch((e) => {
            __out.push("throws:" + (e instanceof RangeError) + ":" + e.message);
        });
        Promise.resolve("v4").finally(() => Promise.reject("finrej")).catch((e) => {
            __out.push("returnedReject:" + e);
        });
        Promise.reject("r4").finally(() => Promise.reject("finrej2")).catch((e) => {
            __out.push("rejReturnedReject:" + e);
        });
        Promise.reject("r6").finally(() => { throw new RangeError("finboom2"); }).catch((e) => {
            __out.push("rejThrows:" + (e instanceof RangeError) + ":" + e.message);
        });
        Promise.resolve("v5").finally(42).then((v) => __out.push("noncallable:" + v));
        Promise.reject("r5").finally(42).catch((e) => __out.push("noncallableRej:" + e));

        const order = [];
        Promise.resolve("a").finally(() => {
            order.push("cb");
        }).then((v) => {
            order.push("then:" + v);
            __out.push("order:" + order.join(","));
        });

        Promise.resolve("v6").finally(() => ({
            then(res) { __out.push("thenableCb"); res("ignored"); }
        })).then((v) => __out.push("thenableReturn:" + v));
        "#,
    );
    assert_eq!(
        out,
        [
            "args:0",
            "noncallable:v5",
            "noncallableRej:r5",
            "order:cb,then:a",
            "pass:value",
            "passRej:reason",
            "rejArgs:0",
            "rejReturnPromise:r2",
            "rejReturnedReject:finrej2",
            "rejThrows:true:finboom2",
            "returnPromise:v2",
            "returnedReject:finrej",
            "thenableCb",
            "thenableReturn:v6",
            "throws:true:finboom",
        ]
        .join("|")
    );
}

#[test]
fn combinator_thenables_and_empty_iterables() {
    let mut rt = make_rt();
    let realm = rt.default_realm();
    let out = run_async_out(
        &mut rt,
        realm,
        r#"
        const delayedThenable = (value, delayTicks) => ({
            then(resolve) {
                let n = delayTicks;
                const tick = () => {
                    if (n-- <= 0) resolve(value);
                    else queueMicrotask(tick);
                };
                queueMicrotask(tick);
            }
        });
        const rejectingThenable = (reason) => ({
            then(_resolve, reject) {
                queueMicrotask(() => reject(reason));
            }
        });

        Promise.all([delayedThenable("a", 2), Promise.resolve("b"), 3]).then((v) => {
            __out.push("all:" + v.join(","));
        });
        Promise.all([Promise.resolve(1), rejectingThenable("bad")]).then(
            () => __out.push("all-bad"),
            (e) => __out.push("all-rej:" + e)
        );
        Promise.all([]).then((v) => __out.push("all-empty:" + v.length));

        Promise.allSettled([delayedThenable("x", 1), rejectingThenable("y"), 7]).then((arr) => {
            __out.push("settled:" + arr.map((o) =>
                o.status + ":" + (o.status === "fulfilled" ? o.value : o.reason)
            ).join(","));
        });
        Promise.allSettled([]).then((arr) => __out.push("settled-empty:" + arr.length));

        Promise.race([delayedThenable("winner", 0), rejectingThenable("later")]).then(
            (v) => __out.push("race-win:" + v),
            (e) => __out.push("race-rej:" + e)
        );
        Promise.race([rejectingThenable("fast"), delayedThenable("slow", 3)]).then(
            (v) => __out.push("race2-win:" + v),
            (e) => __out.push("race2-rej:" + e)
        );
        globalThis.__raceEmptySettled = false;
        Promise.race([]).then(
            () => { __raceEmptySettled = true; },
            () => { __raceEmptySettled = true; }
        );

        Promise.any([rejectingThenable("n1"), Promise.resolve("win"), rejectingThenable("n2")]).then(
            (v) => __out.push("any:" + v)
        );
        Promise.any([rejectingThenable("z1"), rejectingThenable("z2")]).catch((e) => {
            __out.push("any-agg:" + (e instanceof AggregateError) + ":" + e.errors.join(","));
        });
        Promise.any([]).catch((e) => {
            __out.push("any-empty:" + (e instanceof AggregateError) + ":" + (e.errors.length === 0));
        });
        "#,
    );
    assert_eq!(
        out,
        [
            "all-empty:0",
            "all-rej:bad",
            "all:a,b,3",
            "any-agg:true:z1,z2",
            "any-empty:true:true",
            "any:win",
            "race-win:winner",
            "race2-rej:fast",
            "settled-empty:0",
            "settled:fulfilled:x,rejected:y,fulfilled:7",
        ]
        .join("|")
    );
    assert_eq!(
        eval_string(&mut rt, realm, "globalThis.__raceEmptySettled"),
        "false"
    );
}

#[test]
fn rejection_tracker_semantics_preserved() {
    let mut rt = make_rt();
    let realm = rt.default_realm();
    let tracker = eval_value(
        &mut rt,
        realm,
        "const events = []; function track(_p, r, h) { events.push(String(r) + ':' + h); } track;",
    );
    rt.set_promise_rejection_tracker(realm, tracker);
    let val = eval_value(
        &mut rt,
        realm,
        "const p = Promise.reject('boom'); p.catch(() => {}); events.join(',');",
    );
    assert_eq!(rt.format_value(val), "boom:false,boom:true");

    let res = eval_value(
        &mut rt,
        realm,
        "events.length = 0; Promise.reject('e').then(x => x).catch(() => 'ok');",
    );
    let _ = res;
    rt.drain_microtasks(realm).expect("drain");
    assert_eq!(
        eval_string(&mut rt, realm, "events.join(',')"),
        "e:false,e:true"
    );
}

#[test]
fn thenable_reactions_survive_stress_gc() {
    for stress in [false, true] {
        let mut rt = make_rt();
        rt.set_stress_gc(stress);
        if !stress {
            rt.heap.gc_threshold = 64;
        }
        let realm = rt.default_realm();
        eval_value(&mut rt, realm, "globalThis.__results = [];");
        let baseline_native = rt.native_fn_count();
        eval_value(
            &mut rt,
            realm,
            r#"
            for (let i = 0; i < 40; i++) {
                const thenable = {
                    then(resolve) {
                        Promise.resolve(i).then((v) => resolve(v + 1));
                    }
                };
                Promise.resolve(thenable).then((v) => {
                    if (v === i + 1) __results.push(v);
                });
                Promise.all([thenable, Promise.resolve(i)]).then((arr) => {
                    if (arr[0] === i + 1 && arr[1] === i) __results.push(arr[0]);
                });
                Promise.resolve(i).finally(() => thenable).then((v) => {
                    if (v === i) __results.push(-i);
                });
                Promise.any([Promise.reject("no"), thenable]).then((v) => {
                    if (v === i + 1) __results.push(v);
                });
                const held = { id: i };
                Promise.resolve(held).finally(() => ({
                    then(resolve) {
                        queueMicrotask(() => {
                            globalThis.__gcChurn = { round: i, nested: [i, i + 1] };
                            resolve("ignored");
                        });
                    }
                })).then((v) => {
                    if (v === held && v.id === i) __results.push(i + 1);
                });
            }
            "#,
        );
        rt.drain_microtasks(realm).expect("drain failed");
        rt.collect_garbage();
        let summary = eval_string(
            &mut rt,
            realm,
            "__results.length + ':' + __results.reduce((a, b) => a + b, 0)",
        );
        // 40 thenable resolves (i+1), 40 Promise.all (i+1), 40 finally (-i),
        // 40 Promise.any (i+1), 40 finally object pass-through (i+1):
        // count 200, sum 3*820 - 780 + 820 = 2500.
        assert_eq!(summary, "200:2500", "stress={stress}");
        assert!(
            rt.native_fn_count() <= baseline_native + 8,
            "stress={stress}: baseline={}, after={}",
            baseline_native,
            rt.native_fn_count()
        );
    }
}
