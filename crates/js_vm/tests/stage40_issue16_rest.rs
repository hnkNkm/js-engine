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
fn computed_key_rest_declaration_and_assignment() {
    for stress_gc in [false, true] {
        let mut rt = make_rt(stress_gc);
        let realm = rt.default_realm();
        let out = eval_string(
            &mut rt,
            realm,
            r#"
            const out = [];
            const k = "a";
            const { [k]: val = 5, ...rest } = { a: 10, b: 20, c: 30 };
            out.push(val, JSON.stringify(rest));
            const { [k]: missing = 5, ...rest2 } = { b: 20 };
            out.push(missing, JSON.stringify(rest2));
            let v, r;
            ({ [k]: v = 7, ...r } = { a: 11, b: 22, d: 44 });
            out.push(v, JSON.stringify(r));
            ({ [k]: v = 7, ...r } = { b: 22 });
            out.push(v, JSON.stringify(r));
            const k1 = "a", k2 = "c";
            const { [k1]: a1, [k2]: c1, ...r3 } = { a: 1, b: 2, c: 3, d: 4 };
            out.push(a1, c1, JSON.stringify(r3));
            const sym = Symbol("s");
            const obj = { 1: "one", 2: "two", [sym]: "symval", x: "ex" };
            const { [1]: one, [sym]: sv, ...sr } = obj;
            out.push(one, sv, JSON.stringify(sr), Object.getOwnPropertySymbols(sr).length);
            const { a: av, ["a"]: av2, ...dr } = { a: 1, b: 2 };
            out.push(av, av2, JSON.stringify(dr));
            let box = {};
            ({ [k]: box.v, ...box.r } = { a: 1, b: 2 });
            out.push(box.v, JSON.stringify(box.r));
            const symKey = Symbol("k");
            const { [symKey]: skv, ...skr } = { [symKey]: 5, a: 1 };
            out.push(skv, JSON.stringify(skr), Object.getOwnPropertySymbols(skr).length);
            out.join("|");
            "#,
        );
        assert_eq!(
            out,
            r#"10|{"b":20,"c":30}|5|{"b":20}|11|{"b":22,"d":44}|7|{"b":22}|1|3|{"b":2,"d":4}|one|symval|{"2":"two","x":"ex"}|0|1|1|{"b":2}|1|{"b":2}|5|{"a":1}|0"#,
            "stress_gc={stress_gc}"
        );
    }
}

#[test]
fn computed_key_rest_evaluation_order_getters_and_sources() {
    for stress_gc in [false, true] {
        let mut rt = make_rt(stress_gc);
        let realm = rt.default_realm();
        let out = eval_string(
            &mut rt,
            realm,
            r#"
            const out = [];
            const order = [];
            const makeKey = (name, ret) => {
                order.push("key:" + name);
                return { toString() { order.push("coerce:" + name); return ret; } };
            };
            const src = {};
            Object.defineProperty(src, "a", { enumerable: true, get() { order.push("get:a"); return 10; } });
            Object.defineProperty(src, "b", { enumerable: true, get() { order.push("get:b"); return 20; } });
            const { [makeKey("k1", "a")]: av, ...rr } = src;
            out.push(av, JSON.stringify(rr), order.join(","));

            const order2 = [];
            const src2 = {};
            Object.defineProperty(src2, "a", { enumerable: true, get() { order2.push("get:a"); return 1; } });
            Object.defineProperty(src2, "b", { enumerable: true, get() { order2.push("get:b"); return 2; } });
            Object.defineProperty(src2, "c", { enumerable: true, get() { order2.push("get:c"); return 3; } });
            const k1 = { toString() { order2.push("key1"); return "a"; } };
            const k2 = { toString() { order2.push("key2"); return "b"; } };
            const { [k1]: a2, [k2]: b2, ...r2 } = src2;
            out.push(a2, b2, JSON.stringify(r2), order2.join(","));

            const order3 = [];
            const src3 = {};
            Object.defineProperty(src3, "a", { enumerable: true, get() { order3.push("get:a"); return 1; } });
            Object.defineProperty(src3, "b", { enumerable: true, get() { order3.push("get:b"); return 2; } });
            const { a: a3, ...r3 } = src3;
            out.push(a3, JSON.stringify(r3), order3.join(","));

            let coercions = 0;
            const keyObj = { toString() { coercions++; return "a"; } };
            const { [keyObj]: cv, ...cr } = { a: 1, b: 2 };
            out.push(cv, JSON.stringify(cr), coercions);
            const sym2 = Symbol("s2");
            let sc = 0;
            const keyObj2 = {
                [Symbol.toPrimitive](hint) {
                    sc++;
                    return hint === "string" ? sym2 : "wrong";
                },
            };
            const { [keyObj2]: sv2, ...sr2 } = { [sym2]: 7, z: 8 };
            out.push(sv2, JSON.stringify(sr2), sc);
            let keyErr = "";
            try {
                const { [(function () { throw "keyerr"; })()]: x, ...xr } = { a: 1 };
            } catch (e) {
                keyErr = e;
            }
            out.push(keyErr);
            let dupEval = 0;
            const dupKey = () => { dupEval++; return "a"; };
            const { [dupKey()]: d1, [dupKey()]: d2, ...dr } = { a: 9, b: 8 };
            out.push(d1, d2, JSON.stringify(dr), dupEval);

            const src4 = {};
            Object.defineProperty(src4, "a", { value: 1, enumerable: false });
            Object.defineProperty(src4, "b", { value: 2, enumerable: true });
            Object.defineProperty(src4, "c", { value: 3, enumerable: true });
            const { ["a"]: na, ...nr } = src4;
            out.push(na, JSON.stringify(nr));
            const proto = { p: 1 };
            const src5 = Object.create(proto);
            src5.own = 2;
            const { ...ir } = src5;
            out.push(JSON.stringify(ir));
            const { 0: first, length, ...rstr } = "abc";
            out.push(first, length, JSON.stringify(rstr));
            const { 0: arr0, ...rarr } = [10, 20, 30];
            out.push(arr0, JSON.stringify(rarr));

            const plog = [];
            const proxy = new Proxy({ a: 1, b: 2 }, {
                ownKeys(t) { plog.push("ownKeys"); return Reflect.ownKeys(t); },
                getOwnPropertyDescriptor(t, key) {
                    plog.push("gopd:" + String(key));
                    return Reflect.getOwnPropertyDescriptor(t, key);
                },
                get(t, key) { plog.push("get:" + String(key)); return t[key]; },
            });
            const { ["a"]: avp, ...rp } = proxy;
            out.push(avp, JSON.stringify(rp), plog.join(","));
            out.join("|");
            "#,
        );
        assert_eq!(
            out,
            r#"10|{"b":20}|key:k1,coerce:k1,get:a,get:b|1|2|{"c":3}|key1,get:a,key2,get:b,get:c|1|{"b":2}|get:a,get:b|1|{"b":2}|1|7|{"z":8}|1|keyerr|9|9|{"b":8}|2|1|{"b":2,"c":3}|{"own":2}|a|3|{"1":"b","2":"c"}|10|{"1":20,"2":30}|1|{"b":2}|get:a,ownKeys,gopd:b,get:b"#,
            "stress_gc={stress_gc}"
        );
    }
}

#[test]
fn computed_key_rest_nested_params_forof_and_gc_stress() {
    let fns_expected = (0..50)
        .map(|i| format!("{i}:{}", i + 100))
        .collect::<Vec<_>>()
        .join(",");
    let expected = format!(
        "1|{{\"y\":2}}|{{\"b\":3}}|1:{{\"b\":2}}:5,6|9:{{\"b\":2}}:5|1:{{\"b\":2}}|4:{{\"b\":3}}|{fns_expected}|true"
    );
    for stress_gc in [false, true] {
        let mut rt = make_rt(stress_gc);
        let realm = rt.default_realm();
        let out = eval_string(
            &mut rt,
            realm,
            r#"
            const out = [];
            const nested = { a: { x: 1, y: 2 }, b: 3 };
            const { a: { ["x"]: nx, ...innerRest }, ...outerRest } = nested;
            out.push(nx, JSON.stringify(innerRest), JSON.stringify(outerRest));
            const k = "a";
            function f({ [k]: fv = 9, ...fr }, ...args) {
                return fv + ":" + JSON.stringify(fr) + ":" + args.join(",");
            }
            out.push(f({ a: 1, b: 2 }, 5, 6));
            out.push(f({ b: 2 }, 5));
            const acc = [];
            for (const { [k]: ofv, ...ofr } of [{ a: 1, b: 2 }, { b: 3, a: 4 }]) {
                acc.push(ofv + ":" + JSON.stringify(ofr));
            }
            out.push(acc.join("|"));
            const fns = [];
            for (let i = 0; i < 50; i++) {
                const ck = "a" + i;
                const { [ck]: v, ...r } = { ["a" + i]: i, b: i + 100 };
                fns.push(() => v + ":" + r.b);
            }
            out.push(fns.map((f) => f()).join(","));
            let ok = true;
            for (let i = 0; i < 300; i++) {
                const key = "k" + (i % 3);
                const src = { k0: i, k1: i + 1, k2: i + 2, extra: i + 3 };
                const { [key]: v, ...rest } = src;
                if (v !== src[key]) ok = false;
                if (Object.keys(rest).length !== 3) ok = false;
                if (key in rest) ok = false;
                if (rest.extra !== i + 3) ok = false;
            }
            out.push(ok);
            out.join("|");
            "#,
        );
        assert_eq!(out, expected, "stress_gc={stress_gc}");
    }
}
