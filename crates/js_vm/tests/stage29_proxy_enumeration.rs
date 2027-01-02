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
fn for_in_uses_proxy_own_keys_descriptors_and_prototype_chain() {
    for stress_gc in [false, true] {
        let mut rt = make_rt(stress_gc);
        let realm = rt.default_realm();
        let out = eval_string(
            &mut rt,
            realm,
            r#"
            const log = [];
            const sym = Symbol("s");
            const proto = { inherited: 1, shadowed: "proto" };
            Object.defineProperty(proto, "hiddenProto", { value: 2, enumerable: false });
            const target = Object.create(proto);
            target.a = 1;
            Object.defineProperty(target, "ownNonEnum", { value: 3, enumerable: false });
            Object.defineProperty(target, "shadowed", { value: 0, enumerable: false });
            target[sym] = "sym";
            const proxy = new Proxy(target, {
                ownKeys(t) {
                    log.push("ownKeys");
                    return ["b", "virtual", ...Reflect.ownKeys(t)];
                },
                getOwnPropertyDescriptor(t, k) {
                    log.push("gopd:" + String(k));
                    if (k === "b") return { value: 4, writable: true, enumerable: true, configurable: true };
                    if (k === "virtual") return { value: 5, writable: true, enumerable: true, configurable: true };
                    return Reflect.getOwnPropertyDescriptor(t, k);
                },
                get(t, k, r) {
                    log.push("get:" + String(k));
                    return Reflect.get(t, k, r);
                },
                getPrototypeOf(t) {
                    log.push("proto");
                    return Reflect.getPrototypeOf(t);
                },
                has(t, k) {
                    log.push("has:" + String(k));
                    return Reflect.has(t, k);
                },
            });
            const keys = [];
            for (const k in proxy) keys.push(k);
            const ownKeysLog = log.join(",");
            log.length = 0;

            const child = Object.create(proxy);
            child.c = 3;
            const childKeys = [];
            for (const k in child) childKeys.push(k);

            let badThrew = false;
            const fixed = {};
            Object.defineProperty(fixed, "fixed", { value: 1, enumerable: true, configurable: false });
            const bad = new Proxy(fixed, { ownKeys() { return []; } });
            try { for (const k in bad) {} } catch (e) { badThrew = e instanceof TypeError; }

            let undefinedDescSkipped = true;
            const cfg = { x: 1, y: 2 };
            const hideX = new Proxy(cfg, {
                getOwnPropertyDescriptor(t, k) {
                    if (k === "x") return undefined;
                    return Reflect.getOwnPropertyDescriptor(t, k);
                },
            });
            const hiddenKeys = [];
            for (const k in hideX) hiddenKeys.push(k);

            let primKeys = "";
            Object.prototype.__forInPrim = 9;
            const pKeys = [];
            for (const k in "ab") pKeys.push(k);
            delete Object.prototype.__forInPrim;
            primKeys = pKeys.join(",");

            [
                keys.join(","),
                ownKeysLog,
                childKeys.join(","),
                badThrew,
                undefinedDescSkipped && hiddenKeys.join(",") === "y",
                primKeys,
            ].join("|");
            "#,
        );
        assert_eq!(
            out,
            [
                "b,virtual,a,inherited",
                "ownKeys,gopd:b,gopd:virtual,gopd:a,gopd:ownNonEnum,gopd:shadowed,proto",
                "c,b,virtual,a,inherited",
                "true",
                "true",
                "0,1,__forInPrim",
            ]
            .join("|"),
            "stress_gc={stress_gc}"
        );
    }
}

#[test]
fn object_spread_uses_proxy_traps_and_includes_symbols() {
    for stress_gc in [false, true] {
        let mut rt = make_rt(stress_gc);
        let realm = rt.default_realm();
        let out = eval_string(
            &mut rt,
            realm,
            r#"
            const log = [];
            const sym = Symbol("s");
            const target = {
                get x() { log.push("getter:x"); return 1; },
                y: 2,
            };
            Object.defineProperty(target, "hidden", { value: 3, enumerable: false, configurable: true });
            target[sym] = "symval";
            const proxy = new Proxy(target, {
                ownKeys(t) {
                    log.push("ownKeys");
                    return ["virtual", ...Reflect.ownKeys(t)];
                },
                getOwnPropertyDescriptor(t, k) {
                    log.push("gopd:" + String(k));
                    if (k === "virtual") return { value: 7, writable: true, enumerable: true, configurable: true };
                    return Reflect.getOwnPropertyDescriptor(t, k);
                },
                get(t, k, r) {
                    log.push("get:" + String(k));
                    if (k === "virtual") return 7;
                    if (k === "y") return 20;
                    return Reflect.get(t, k, r);
                },
            });
            const spread = { ...proxy };
            const keys = Object.keys(spread).join(",");
            const values = [spread.virtual, spread.x, spread.y, spread[sym], spread.hidden].join(":");
            const syms = Object.getOwnPropertySymbols(spread).length === 1 && Object.getOwnPropertySymbols(spread)[0] === sym;
            const trapLog = log.join(",");

            const plain = { get a() { return 5; }, b: 6 };
            const plainSpread = { ...plain };
            const strSpread = { ..."ab" };
            const arr = [10, , 30];
            arr.extra = 4;
            const arrSpread = { ...arr };
            const nullSpread = { ...null, ...undefined, ...plainSpread };
            const { b, ...rest } = { a: 1, b: 2, c: 3 };
            const restSym = { keep: 1, [sym]: 8 };
            const { keep, ...restWithSym } = restSym;

            let badThrew = false;
            const fixed = {};
            Object.defineProperty(fixed, "fixed", { value: 1, enumerable: true, configurable: false });
            const bad = new Proxy(fixed, { ownKeys() { return []; } });
            try { const x = { ...bad }; } catch (e) { badThrew = e instanceof TypeError; }

            [
                keys,
                values,
                syms,
                trapLog,
                Object.keys(plainSpread).join(",") + ":" + plainSpread.a + ":" + plainSpread.b,
                Object.keys(strSpread).join(",") + ":" + strSpread[0] + ":" + strSpread[1],
                Object.keys(arrSpread).join(",") + ":" + arrSpread[0] + ":" + arrSpread[2] + ":" + arrSpread.extra,
                Object.keys(nullSpread).join(",") + ":" + nullSpread.a + ":" + nullSpread.b,
                b + ":" + Object.keys(rest).join(","),
                keep + ":" + restWithSym[sym] + ":" + ("keep" in restWithSym),
                badThrew,
            ].join("|");
            "#,
        );
        assert_eq!(
            out,
            [
                "virtual,x,y",
                "7:1:20:symval:",
                "true",
                "ownKeys,gopd:virtual,get:virtual,gopd:x,get:x,getter:x,gopd:y,get:y,gopd:hidden,gopd:Symbol(s),get:Symbol(s)",
                "a,b:5:6",
                "0,1:a:b",
                "0,2,extra:10:30:4",
                "a,b:5:6",
                "2:a,c",
                "1:8:false",
                "true",
            ]
            .join("|"),
            "stress_gc={stress_gc}"
        );
    }
}

#[test]
fn proxy_enumeration_survives_stress_gc() {
    let mut rt = make_rt(true);
    let realm = rt.default_realm();
    let out = eval_string(
        &mut rt,
        realm,
        r#"
        for (let i = 0; i < 60; i++) {
            const sym = Symbol("s");
            const target = { a: i, [sym]: "v" + i };
            const p = new Proxy(target, {
                ownKeys(t) { return ["v", ...Reflect.ownKeys(t)]; },
                getOwnPropertyDescriptor(t, k) {
                    if (k === "v") return { value: i + 1, writable: true, enumerable: true, configurable: true };
                    return Reflect.getOwnPropertyDescriptor(t, k);
                },
                get(t, k, r) {
                    if (k === "v") return i + 1;
                    return Reflect.get(t, k, r);
                },
            });
            const keys = [];
            for (const k in p) keys.push(k);
            const spread = { ...p };
            if (keys.join(",") !== "v,a" || spread.v !== i + 1 || spread.a !== i || spread[sym] !== "v" + i) {
                throw new Error("BAD:" + i);
            }
        }
        "OK";
        "#,
    );
    assert_eq!(out, "OK");
}
