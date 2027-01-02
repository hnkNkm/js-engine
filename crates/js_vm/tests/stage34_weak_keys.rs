use js_vm::{BufferHostHooks, HostObject, JsValue, RealmId, Runtime, TraceSink};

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

struct TracingHost {
    child: Option<JsValue>,
}

impl HostObject for TracingHost {
    fn type_name(&self) -> &str {
        "TracingHost"
    }

    fn trace(&self, tracer: &mut dyn TraceSink) {
        if let Some(child) = self.child {
            tracer.mark_value(child);
        }
    }
}

#[test]
fn weak_keys_accept_all_object_like_and_non_registered_symbols() {
    for stress_gc in [false, true] {
        let mut rt = make_rt(stress_gc);
        let realm = rt.default_realm();
        let out = eval_string(
            &mut rt,
            realm,
            r#"
            const wm = new WeakMap();
            const fn = function named() {};
            const arrow = () => 1;
            const bound = fn.bind(null);
            const arr = [];
            const obj = {};
            const sym = Symbol("weak");
            const wellKnown = Symbol.iterator;
            const keys = [
                ["fn", fn],
                ["arrow", arrow],
                ["bound", bound],
                ["arr", arr],
                ["obj", obj],
                ["Object", Object],
                ["Array", Array],
                ["max", Math.max],
                ["sym", sym],
                ["wellKnown", wellKnown],
            ];
            const setResults = [];
            let i = 0;
            for (const [name, key] of keys) {
                wm.set(key, ++i);
                setResults.push(name + ":" + wm.get(key) + ":" + wm.has(key));
            }
            const deleted = wm.delete(fn);
            const afterDelete = [wm.has(fn), wm.get(fn)];
            const ws = new WeakSet();
            const wsResults = [];
            for (const [name, key] of keys) {
                ws.add(key);
                wsResults.push(name + ":" + ws.has(key));
            }
            const wsDeleted = ws.delete(arr);
            const wsAfterDelete = [ws.has(arr), ws.delete(arr)];
            const wrFn = new WeakRef(fn);
            const wrArr = new WeakRef(arr);
            const wrSym = new WeakRef(sym);
            const wrNative = new WeakRef(Math.max);
            const ctorWm = new WeakMap([[fn, 10], [arr, 20], [sym, 30], [Object, 40]]);
            const ctorWs = new WeakSet([fn, arr, sym, Object]);
            const badSet = [];
            for (const bad of [Symbol.for("reg"), 1, "x", null, undefined, true]) {
                try { wm.set(bad, 1); badSet.push("no"); }
                catch (e) { badSet.push(e.name); }
            }
            const badWs = [];
            for (const bad of [Symbol.for("reg"), 1, "x", null, undefined]) {
                try { ws.add(bad); badWs.push("no"); }
                catch (e) { badWs.push(e.name); }
            }
            const badCtor = [];
            for (const src of [
                () => new WeakRef(Symbol.for("reg")),
                () => new WeakRef(1),
                () => new WeakMap([[Symbol.for("reg"), 1]]),
                () => new WeakSet([1]),
            ]) {
                try { src(); badCtor.push("no"); }
                catch (e) { badCtor.push(e.name); }
            }
            const nonKeys = [1, "x", null, undefined, true, Symbol.for("reg")];
            const wmNon = nonKeys.map((k) => [wm.get(k) === undefined, wm.has(k), wm.delete(k)]);
            const wsNon = nonKeys.map((k) => [ws.has(k), ws.delete(k)]);
            [
                setResults.join(","),
                deleted,
                afterDelete.join(","),
                wsResults.join(","),
                wsDeleted,
                wsAfterDelete.join(","),
                wrFn.deref() === fn,
                wrArr.deref() === arr,
                wrSym.deref() === sym,
                wrNative.deref() === Math.max,
                ctorWm.get(fn),
                ctorWm.get(arr),
                ctorWm.get(sym),
                ctorWm.get(Object),
                ctorWs.has(fn),
                ctorWs.has(arr),
                ctorWs.has(sym),
                ctorWs.has(Object),
                badSet.join(","),
                badWs.join(","),
                badCtor.join(","),
                wmNon.every((x) => x[0] && !x[1] && !x[2]),
                wsNon.every((x) => !x[0] && !x[1]),
            ].join("|");
            "#,
        );
        assert_eq!(
            out,
            "fn:1:true,arrow:2:true,bound:3:true,arr:4:true,obj:5:true,Object:6:true,Array:7:true,max:8:true,sym:9:true,wellKnown:10:true|true|false,|fn:true,arrow:true,bound:true,arr:true,obj:true,Object:true,Array:true,max:true,sym:true,wellKnown:true|true|false,false|true|true|true|true|10|20|30|40|true|true|true|true|TypeError,TypeError,TypeError,TypeError,TypeError,TypeError|TypeError,TypeError,TypeError,TypeError,TypeError|TypeError,TypeError,TypeError,TypeError|true|true",
            "stress_gc={stress_gc}"
        );
    }
}

#[test]
fn weak_map_ephemerons_and_weak_ref_clear_for_js_key_types() {
    for stress_gc in [false, true] {
        let mut rt = make_rt(stress_gc);
        let realm = rt.default_realm();
        eval_value(
            &mut rt,
            realm,
            r#"
            globalThis.__wm = new WeakMap();

            let kObj = {};
            let vObj = {};
            globalThis.__wrKeyObj = new WeakRef(kObj);
            globalThis.__wrValObj = new WeakRef(vObj);
            __wm.set(kObj, vObj);
            kObj = null;
            vObj = null;

            let kArr = [];
            let vArr = {};
            globalThis.__wrKeyArr = new WeakRef(kArr);
            globalThis.__wrValArr = new WeakRef(vArr);
            __wm.set(kArr, vArr);
            kArr = null;
            vArr = null;

            let kFn = function () {};
            let vFn = {};
            globalThis.__wrKeyFn = new WeakRef(kFn);
            globalThis.__wrValFn = new WeakRef(vFn);
            __wm.set(kFn, vFn);
            kFn = null;
            vFn = null;

            let kArrow = () => 1;
            let vArrow = {};
            globalThis.__wrKeyArrow = new WeakRef(kArrow);
            globalThis.__wrValArrow = new WeakRef(vArrow);
            __wm.set(kArrow, vArrow);
            kArrow = null;
            vArrow = null;

            let kBound = (function () {}).bind(null);
            let vBound = {};
            globalThis.__wrKeyBound = new WeakRef(kBound);
            globalThis.__wrValBound = new WeakRef(vBound);
            __wm.set(kBound, vBound);
            kBound = null;
            vBound = null;

            let kSym = Symbol("weak-key");
            let vSym = {};
            globalThis.__wrKeySym = new WeakRef(kSym);
            globalThis.__wrValSym = new WeakRef(vSym);
            __wm.set(kSym, vSym);
            kSym = null;
            vSym = null;

            // Ephemeron fixpoint chain: live k1 -> v1 -> k2 -> v2.
            globalThis.__k1 = {};
            globalThis.__wm1 = new WeakMap();
            globalThis.__wm2 = new WeakMap();
            let v1 = {};
            let k2 = {};
            let v2 = {};
            v1.k2 = k2;
            globalThis.__wrV2 = new WeakRef(v2);
            __wm1.set(globalThis.__k1, v1);
            __wm2.set(k2, v2);
            v1 = null;
            k2 = null;
            v2 = null;

            // WeakMap key/value cycle must not keep itself alive.
            let cycleKey = {};
            let cycleVal = {};
            cycleVal.selfKey = cycleKey;
            globalThis.__wrCycleKey = new WeakRef(cycleKey);
            globalThis.__wrCycleVal = new WeakRef(cycleVal);
            __wm.set(cycleKey, cycleVal);
            cycleKey = null;
            cycleVal = null;

            // WeakSet does not retain its keys.
            globalThis.__ws = new WeakSet();
            let wsKey = [];
            globalThis.__wrWsKey = new WeakRef(wsKey);
            __ws.add(wsKey);
            wsKey = null;

            // WeakRef to each kind of weak key.
            globalThis.__wrTargetFn = new WeakRef(function () {});
            globalThis.__wrTargetArr = new WeakRef([]);
            globalThis.__wrTargetSym = new WeakRef(Symbol("target"));
            globalThis.__wrTargetBound = new WeakRef((function () {}).bind(null));

            // Live key keeps its value alive through the ephemeron.
            globalThis.__liveKey = [];
            globalThis.__wmLive = new WeakMap();
            let liveVal = {};
            globalThis.__wrLiveVal = new WeakRef(liveVal);
            __wmLive.set(globalThis.__liveKey, liveVal);
            liveVal = null;
            "#,
        );
        rt.collect_garbage();
        let before = eval_string(
            &mut rt,
            realm,
            r#"
            [
                __wrKeyObj.deref() === undefined,
                __wrValObj.deref() === undefined,
                __wrKeyArr.deref() === undefined,
                __wrValArr.deref() === undefined,
                __wrKeyFn.deref() === undefined,
                __wrValFn.deref() === undefined,
                __wrKeyArrow.deref() === undefined,
                __wrValArrow.deref() === undefined,
                __wrKeyBound.deref() === undefined,
                __wrValBound.deref() === undefined,
                __wrKeySym.deref() === undefined,
                __wrValSym.deref() === undefined,
                __wrV2.deref() !== undefined,
                __wrCycleKey.deref() === undefined,
                __wrCycleVal.deref() === undefined,
                __wrWsKey.deref() === undefined,
                __wrTargetFn.deref() === undefined,
                __wrTargetArr.deref() === undefined,
                __wrTargetSym.deref() === undefined,
                __wrTargetBound.deref() === undefined,
                __wrLiveVal.deref() !== undefined,
                __wmLive.get(__liveKey) === __wrLiveVal.deref(),
            ].join("|");
            "#,
        );
        assert_eq!(
            before,
            "true|true|true|true|true|true|true|true|true|true|true|true|true|true|true|true|true|true|true|true|true|true",
            "stress_gc={stress_gc}"
        );

        // Dropping the root of the ephemeron chain clears the whole chain.
        eval_value(
            &mut rt,
            realm,
            r#"
            globalThis.__k1 = null;
            globalThis.__liveKey = null;
            "#,
        );
        rt.collect_garbage();
        let after = eval_string(
            &mut rt,
            realm,
            "[__wrV2.deref() === undefined, __wrLiveVal.deref() === undefined].join('|')",
        );
        assert_eq!(after, "true|true", "stress_gc={stress_gc}");
    }
}

#[test]
fn host_object_weak_keys_trace_and_collection() {
    for stress_gc in [false, true] {
        let mut rt = make_rt(stress_gc);
        let realm = rt.default_realm();
        let child = eval_value(
            &mut rt,
            realm,
            "globalThis.__child = { tag: 1 }; globalThis.__wrChild = new WeakRef(__child); __child",
        );
        let host = rt.alloc_host_object(TracingHost { child: Some(child) });
        rt.set_global_str(realm, "__host", host);

        let child2 = eval_value(
            &mut rt,
            realm,
            "globalThis.__child2 = { tag: 2 }; globalThis.__wrChild2 = new WeakRef(__child2); __child2",
        );
        let host2 = rt.alloc_host_object(TracingHost {
            child: Some(child2),
        });
        rt.set_global_str(realm, "__host2", host2);
        eval_value(
            &mut rt,
            realm,
            r#"
            globalThis.__wmHost = new WeakMap();
            globalThis.__wsHost = new WeakSet();
            globalThis.__wrHost = new WeakRef(__host);
            let hostVal = { fromHost: true };
            globalThis.__wrHostVal = new WeakRef(hostVal);
            __wmHost.set(__host, hostVal);
            __wsHost.add(__host);
            hostVal = null;
            globalThis.__child = null;

            // A host object stored as a WeakMap value is marked through a live
            // key, and its trace hook keeps its child alive.
            globalThis.__hostKey = [];
            globalThis.__wmHostValue = new WeakMap();
            globalThis.__wrHost2 = new WeakRef(__host2);
            __wmHostValue.set(__hostKey, __host2);
            globalThis.__host2 = null;
            globalThis.__child2 = null;
            "#,
        );
        rt.collect_garbage();
        let alive = eval_string(
            &mut rt,
            realm,
            r#"
            [
                __wrHost.deref() === __host,
                __wrHostVal.deref() !== undefined,
                __wmHost.get(__host) === __wrHostVal.deref(),
                __wsHost.has(__host),
                __wrChild.deref() !== undefined,
                __wrHost2.deref() !== undefined,
                __wrChild2.deref() !== undefined,
            ].join("|");
            "#,
        );
        assert_eq!(
            alive, "true|true|true|true|true|true|true",
            "stress_gc={stress_gc}"
        );

        eval_value(&mut rt, realm, "globalThis.__host = null;");
        rt.collect_garbage();
        let dead = eval_string(
            &mut rt,
            realm,
            "[__wrHost.deref() === undefined, __wrHostVal.deref() === undefined, __wrChild.deref() === undefined, __wrHost2.deref() !== undefined, __wrChild2.deref() !== undefined].join('|')",
        );
        assert_eq!(dead, "true|true|true|true|true", "stress_gc={stress_gc}");

        eval_value(&mut rt, realm, "globalThis.__hostKey = null;");
        rt.collect_garbage();
        let dead2 = eval_string(
            &mut rt,
            realm,
            "[__wrHost2.deref() === undefined, __wrChild2.deref() === undefined].join('|')",
        );
        assert_eq!(dead2, "true|true", "stress_gc={stress_gc}");
    }
}

#[test]
fn weak_keys_work_across_realms() {
    let mut rt = make_rt(false);
    let realm1 = rt.default_realm();
    let realm2 = rt.create_realm();
    let fn_val = eval_value(&mut rt, realm1, "(function crossRealmFn() {})");
    let sym_val = eval_value(&mut rt, realm1, "Symbol('cross-realm')");
    rt.set_global_str(realm2, "__crossFn", fn_val);
    rt.set_global_str(realm2, "__crossSym", sym_val);
    let out = eval_string(
        &mut rt,
        realm2,
        r#"
        const wm = new WeakMap();
        const ws = new WeakSet();
        wm.set(__crossFn, 1);
        wm.set(__crossSym, 2);
        ws.add(__crossFn);
        ws.add(__crossSym);
        const wr = new WeakRef(__crossSym);
        [wm.get(__crossFn), wm.get(__crossSym), ws.has(__crossFn), ws.has(__crossSym), wr.deref() === __crossSym].join("|");
        "#,
    );
    assert_eq!(out, "1|2|true|true|true");
}

#[test]
fn weak_collection_stress_allocations() {
    let mut rt = make_rt(true);
    let realm = rt.default_realm();
    eval_value(
        &mut rt,
        realm,
        r#"
        globalThis.__wmStress = new WeakMap();
        globalThis.__wrStress = [];
        for (let i = 0; i < 20; i++) {
            let key = i % 2 === 0 ? function () {} : [];
            let val = { i };
            __wmStress.set(key, val);
            __wrStress.push(new WeakRef(key), new WeakRef(val));
            key = null;
            val = null;
        }
        globalThis.__liveStress = Symbol("live");
        globalThis.__wrLiveStressVal = new WeakRef({ ok: true });
        __wmStress.set(__liveStress, __wrLiveStressVal.deref());
        "#,
    );
    rt.collect_garbage();
    let out = eval_string(
        &mut rt,
        realm,
        r#"
        let allCleared = true;
        for (const wr of __wrStress) {
            if (wr.deref() !== undefined) allCleared = false;
        }
        [
            allCleared,
            __wrLiveStressVal.deref() !== undefined,
            __wmStress.get(__liveStress) === __wrLiveStressVal.deref(),
        ].join("|");
        "#,
    );
    assert_eq!(out, "true|true|true");
}
