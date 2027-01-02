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

#[test]
fn promise_and_bind_soak_reclaims_native_functions() {
    for (stress, iterations) in [(false, 2000usize), (true, 250usize)] {
        let mut rt = make_rt();
        rt.set_stress_gc(stress);
        if !stress {
            rt.heap.gc_threshold = 128;
        }
        let realm = rt.default_realm();
        eval_value(
            &mut rt,
            realm,
            r#"
            globalThis.keepBase = { x: 5 };
            globalThis.keepBound = (function(a, b) {
                return this.x + a + b;
            }).bind(globalThis.keepBase, 2, 3);
            globalThis.keepPromise = Promise.resolve(41);
            "#,
        );
        rt.drain_microtasks(realm).expect("drain failed");
        rt.collect_garbage();

        let baseline_native = rt.native_fn_count();
        let baseline_objects = rt.heap.live_object_count();
        let baseline_bytes = rt.approx_heap_bytes();
        let baseline_collections = rt.heap.gc_collections;

        let src = format!(
            r#"
            let sink = 0;
            for (let i = 0; i < {iterations}; i++) {{
                const target = {{ x: i }};
                const bound = (function(a, b) {{
                    return a + b + this.x;
                }}).bind(target, i, 1);
                sink += bound();
                const p = new Promise((resolve) => resolve(i));
                p.then((v) => v + 1);
                const s = Symbol("tmp" + i);
                if (typeof s === "symbol") sink += 0;
            }}
            sink;
            "#
        );
        let val = eval_value(&mut rt, realm, &src);
        assert_eq!(
            val.as_int32(),
            Some((iterations * iterations) as i32),
            "stress={stress}"
        );
        rt.drain_microtasks(realm).expect("drain failed");
        rt.collect_garbage();

        let after_native = rt.native_fn_count();
        assert!(
            after_native <= baseline_native + 8,
            "native fns leaked (stress={stress}): baseline={baseline_native}, after={after_native}"
        );
        let after_objects = rt.heap.live_object_count();
        assert!(
            after_objects <= baseline_objects + 32,
            "objects leaked (stress={stress}): baseline={baseline_objects}, after={after_objects}"
        );
        let after_bytes = rt.approx_heap_bytes();
        assert!(
            after_bytes <= baseline_bytes + 64 * 1024,
            "heap grew (stress={stress}): baseline={baseline_bytes}, after={after_bytes}"
        );
        assert!(
            rt.heap.gc_collections > baseline_collections,
            "expected automatic GC collections (stress={stress})"
        );

        assert_eq!(
            eval_string(&mut rt, realm, "keepBound()"),
            "10",
            "stress={stress}"
        );
        assert_eq!(
            eval_string(&mut rt, realm, "keepBase.x"),
            "5",
            "stress={stress}"
        );
        eval_value(
            &mut rt,
            realm,
            "globalThis.keepSeen = 0; keepPromise.then((v) => { keepSeen = v; });",
        );
        rt.drain_microtasks(realm).expect("drain failed");
        assert_eq!(
            eval_string(&mut rt, realm, "keepSeen"),
            "41",
            "stress={stress}"
        );

        let before_settler = rt.native_fn_count();
        eval_value(
            &mut rt,
            realm,
            "globalThis.retainedResolve = null; new Promise((resolve) => { globalThis.retainedResolve = resolve; });",
        );
        rt.collect_garbage();
        assert_eq!(
            eval_string(&mut rt, realm, "typeof retainedResolve"),
            "function",
            "stress={stress}"
        );
        assert_eq!(
            eval_string(&mut rt, realm, "retainedResolve(123)"),
            "undefined",
            "stress={stress}"
        );
        eval_value(&mut rt, realm, "globalThis.retainedResolve = null;");
        rt.collect_garbage();
        assert!(
            rt.native_fn_count() <= before_settler,
            "pending promise/settler leaked (stress={stress}): before={before_settler}, after={}",
            rt.native_fn_count()
        );
    }
}

#[test]
fn symbol_soak_collects_ordinary_symbols_and_keeps_registry() {
    for (stress, iterations) in [(false, 3000usize), (true, 300usize)] {
        let mut rt = make_rt();
        rt.set_stress_gc(stress);
        if !stress {
            rt.heap.gc_threshold = 128;
        }
        let realm = rt.default_realm();
        eval_value(
            &mut rt,
            realm,
            r#"
            globalThis.keepSym = Symbol("keep");
            globalThis.regSym = Symbol.for("shared-key");
            globalThis.symHolder = {};
            globalThis.symHolder[Symbol("hidden-key")] = 7;
            "#,
        );
        rt.collect_garbage();
        let baseline_symbols = rt.live_symbol_count();
        let baseline_collections = rt.heap.gc_collections;

        let src = format!(
            r#"
            let total = 0;
            for (let i = 0; i < {iterations}; i++) {{
                const s = Symbol("s" + (i & 15));
                const o = {{}};
                o[s] = i;
                if (typeof s === "symbol") total += 1;
                if (Symbol.keyFor(Symbol.for("shared-key")) === "shared-key") total += 0;
            }}
            total;
            "#
        );
        let val = eval_value(&mut rt, realm, &src);
        assert_eq!(val.as_int32(), Some(iterations as i32), "stress={stress}");
        rt.collect_garbage();

        let after_symbols = rt.live_symbol_count();
        assert!(
            after_symbols <= baseline_symbols + 2,
            "symbols leaked (stress={stress}): baseline={baseline_symbols}, after={after_symbols}"
        );
        assert!(
            rt.heap.gc_collections > baseline_collections,
            "expected automatic GC collections (stress={stress})"
        );

        let out = eval_string(
            &mut rt,
            realm,
            r#"
            const hidden = Object.getOwnPropertySymbols(globalThis.symHolder);
            [
                globalThis.keepSym.description,
                Symbol.keyFor(globalThis.regSym),
                Symbol.for("shared-key") === globalThis.regSym,
                globalThis.keepSym.toString(),
                hidden.length,
                hidden[0].description,
                globalThis.symHolder[hidden[0]],
            ].join("|");
            "#,
        );
        assert_eq!(
            out, "keep|shared-key|true|Symbol(keep)|1|hidden-key|7",
            "stress={stress}"
        );
    }
}

#[test]
fn realm_destroy_reclaims_objects_and_slot_is_reused() {
    let mut rt = make_rt();
    let default_realm = rt.default_realm();
    eval_value(&mut rt, default_realm, "globalThis.persisted = { v: 1 };");
    rt.collect_garbage();

    let base_objects = rt.heap.live_object_count();
    let base_native = rt.native_fn_count();
    let base_bytes = rt.approx_heap_bytes();

    let realm = rt.create_realm();
    assert_ne!(realm, default_realm);
    assert!(rt.is_realm_alive(realm));
    eval_value(
        &mut rt,
        realm,
        r#"
        var leaked = { big: [1, 2, 3] };
        let lex = 9;
        Promise.resolve().then(() => {});
        "#,
    );
    rt.drain_microtasks(realm).expect("drain failed");
    rt.eval_module(
        realm,
        "entry",
        "mem.js",
        Some("export const value = 1;"),
        false,
    )
    .expect("module eval failed");
    let object_atom = rt.intern("Object");
    let tracker = rt.get_global(default_realm, object_atom);
    rt.set_promise_rejection_tracker(realm, tracker);
    assert!(!rt.realms[realm.0 as usize].global_lexicals.is_empty());
    assert!(!rt.realms[realm.0 as usize].module_cache.is_empty());

    let before_destroy_objects = rt.heap.live_object_count();
    let before_destroy_bytes = rt.approx_heap_bytes();

    assert!(rt.destroy_realm(realm));
    assert!(!rt.destroy_realm(realm));
    assert!(!rt.destroy_realm(default_realm));
    assert!(!rt.destroy_realm(RealmId(9999)));
    assert!(rt.is_realm_alive(default_realm));
    assert!(!rt.is_realm_alive(realm));
    assert!(rt.realms[realm.0 as usize].destroyed);
    assert!(rt.realms[realm.0 as usize].global_lexicals.is_empty());
    assert!(rt.realms[realm.0 as usize].module_cache.is_empty());
    assert!(rt.realms[realm.0 as usize]
        .promise_rejection_tracker
        .is_undefined());

    let leaked_atom = rt.intern("leaked");
    assert!(rt.get_global(realm, leaked_atom).is_undefined());
    assert!(rt.eval_script(realm, "1 + 1", false).is_err());
    assert!(rt
        .eval_module(realm, "entry", "x.js", Some("export const x = 1;"), false)
        .is_err());
    assert!(rt.drain_microtasks(realm).is_err());
    let ignored_atom = rt.intern("ignored");
    rt.set_global(realm, ignored_atom, JsValue::from_int32(1));
    assert!(!rt.delete_global_str(realm, "ignored"));

    rt.collect_garbage();
    let after_objects = rt.heap.live_object_count();
    let after_native = rt.native_fn_count();
    let after_bytes = rt.approx_heap_bytes();
    assert!(
        after_objects <= base_objects + 4,
        "realm objects leaked: base={base_objects}, before={before_destroy_objects}, after={after_objects}"
    );
    assert!(
        after_native <= base_native + 4,
        "realm native fns leaked: base={base_native}, after={after_native}"
    );
    assert!(
        after_bytes + 1024 < before_destroy_bytes,
        "destroy did not reduce heap: before={before_destroy_bytes}, after={after_bytes}"
    );
    assert!(
        after_bytes <= base_bytes + 32 * 1024,
        "heap did not return near baseline: base={base_bytes}, after={after_bytes}"
    );

    let reused = rt.create_realm();
    assert_eq!(reused, realm);
    assert_eq!(rt.realms.len(), 2);
    assert!(rt.is_realm_alive(reused));
    assert_eq!(eval_string(&mut rt, reused, "40 + 2"), "42");
    assert!(rt.destroy_realm(reused));
    rt.collect_garbage();

    for _ in 0..12 {
        let r = rt.create_realm();
        assert_eq!(r, realm);
        assert_eq!(rt.realms.len(), 2);
        eval_value(&mut rt, r, "const tmp = { y: 1 };");
        assert!(rt.destroy_realm(r));
        rt.collect_garbage();
    }
    assert_eq!(rt.realms.len(), 2);
    let final_objects = rt.heap.live_object_count();
    let final_native = rt.native_fn_count();
    assert!(
        final_objects <= base_objects + 4,
        "realm slot reuse leaked objects: base={base_objects}, final={final_objects}"
    );
    assert!(
        final_native <= base_native + 4,
        "realm slot reuse leaked native fns: base={base_native}, final={final_native}"
    );
    assert_eq!(eval_string(&mut rt, default_realm, "persisted.v"), "1");
}

#[test]
fn incremental_gc_preserves_new_native_functions_and_symbols() {
    let mut rt = make_rt();
    let realm = rt.default_realm();
    rt.heap.gc_threshold = usize::MAX;
    eval_value(
        &mut rt,
        realm,
        r#"
        globalThis.soak = [];
        for (let i = 0; i < 200; i++) {
            soak.push({ i, nested: [i, i + 1], tag: "v" + i });
        }
        globalThis.slot = null;
        globalThis.seen = -1;
        "#,
    );
    rt.collect_garbage();
    let base_objects = rt.heap.live_object_count();
    let base_native = rt.native_fn_count();

    let mut completed = false;
    for round in 0..5000usize {
        let src = format!(
            "globalThis.slot = {{ sym: Symbol('round-{round}'), fn: (function() {{ return {round}; }}).bind(null), p: Promise.resolve({round}) }};"
        );
        eval_value(&mut rt, realm, &src);
        if round % 17 == 0 {
            assert_eq!(
                eval_string(&mut rt, realm, "slot.fn()"),
                round.to_string(),
                "round={round}"
            );
        }
        if rt.gc_step(16) {
            completed = true;
            break;
        }
    }
    assert!(completed, "incremental GC did not complete");
    assert_eq!(
        eval_string(
            &mut rt,
            realm,
            r#"
            const r = slot.fn();
            slot.p.then((v) => { globalThis.seen = v; });
            slot.sym.description === "round-" + r &&
                slot.p instanceof Promise &&
                r.toString() === slot.sym.description.slice(6);
            "#
        ),
        "true"
    );
    rt.drain_microtasks(realm).expect("drain failed");
    assert_eq!(eval_string(&mut rt, realm, "seen === slot.fn()"), "true");
    assert_eq!(
        eval_string(
            &mut rt,
            realm,
            "soak.length === 200 && soak[199].nested[1] === 200"
        ),
        "true"
    );

    rt.collect_garbage();
    let after_native = rt.native_fn_count();
    assert!(
        after_native <= base_native + 8,
        "incremental soak leaked native fns: base={base_native}, after={after_native}"
    );
    let after_objects = rt.heap.live_object_count();
    assert!(
        after_objects <= base_objects + 16,
        "incremental soak leaked objects: base={base_objects}, after={after_objects}"
    );
}

#[test]
fn incremental_gc_preserves_promise_reactions_created_during_marking() {
    let mut rt = make_rt();
    let realm = rt.default_realm();
    rt.heap.gc_threshold = usize::MAX;
    eval_value(
        &mut rt,
        realm,
        "globalThis.results = []; globalThis.source = Promise.resolve(7);",
    );
    rt.drain_microtasks(realm).expect("drain failed");
    rt.collect_garbage();

    assert!(!rt.gc_step(2), "marking completed unexpectedly early");
    eval_value(
        &mut rt,
        realm,
        r#"
        source.then((v) => { results.push(v * 6); });
        Promise.resolve(3).then((v) => { results.push(v * 2); });
        Promise.all([Promise.resolve(1), Promise.resolve(2)]).then((arr) => {
            results.push(arr[0] + arr[1]);
        });
        Promise.any([Promise.reject("no"), Promise.resolve(9)]).then((v) => {
            results.push(v);
        });
        Promise.allSettled([Promise.resolve(5)]).then((arr) => {
            results.push(arr[0].value);
        });
        Promise.resolve(8).finally(() => { results.push(-1); });
        "#,
    );
    let mut completed = false;
    for _ in 0..100_000 {
        if rt.gc_step(4) {
            completed = true;
            break;
        }
    }
    assert!(completed, "incremental GC did not finish");
    rt.collect_garbage();
    rt.drain_microtasks(realm).expect("drain failed");
    assert_eq!(
        eval_string(
            &mut rt,
            realm,
            "results.slice().sort((a, b) => a - b).join(',')"
        ),
        "-1,3,5,6,9,42"
    );
}
