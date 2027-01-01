use js_vm::{BufferHostHooks, Runtime, VmError};

fn make_rt() -> Runtime {
    Runtime::new(Box::new(BufferHostHooks::default()))
}

#[test]
fn to_primitive_and_well_known_symbols() {
    let mut rt = make_rt();
    let realm = rt.default_realm();
    let src = r#"
        const custom = {
            [Symbol.toPrimitive](hint) {
                if (hint === "string") return "STR";
                if (hint === "number") return 40;
                return 10;
            }
        };
        const ordinary = {
            valueOf() { return 5; },
            toString() { return "FIVE"; }
        };
        const sym = Symbol("hello");
        [
            custom + 2,
            `${custom}`,
            +custom,
            ordinary + 3,
            `${ordinary}`,
            sym.description,
            Object.prototype.toString.call(new Map()),
            Object.prototype.toString.call(new Date(0)),
            Object.prototype.toString.call({ [Symbol.toStringTag]: "CustomTag" }),
        ].join("|");
    "#;
    let out = rt.eval_script(realm, src, false).unwrap();
    assert_eq!(
        rt.format_value(out),
        "12|STR|40|8|FIVE|hello|[object Map]|[object Date]|[object CustomTag]"
    );
}

#[test]
fn object_spec_methods_seal_prevent_extensions_and_symbols() {
    let mut rt = make_rt();
    let realm = rt.default_realm();
    let src = r#"
        const sym = Symbol("secret");
        const obj = Object.fromEntries([["a", 1], ["b", 2]]);
        obj[sym] = 99;
        Object.defineProperty(obj, "hidden", {
            value: 7,
            writable: true,
            enumerable: false,
            configurable: true,
        });
        const names = Object.getOwnPropertyNames(obj).join(",");
        const syms = Object.getOwnPropertySymbols(obj).length;
        const pieA = obj.propertyIsEnumerable("a");
        const pieH = obj.propertyIsEnumerable("hidden");
        const proto = { p: 1 };
        const child = Object.create(proto);
        const isProto = proto.isPrototypeOf(child);

        const ext = { x: 1 };
        const extBefore = Object.isExtensible(ext);
        Object.preventExtensions(ext);
        ext.y = 2;
        const extAfter = Object.isExtensible(ext);

        const sealed = { s: 10 };
        Object.seal(sealed);
        sealed.s = 20;
        delete sealed.s;
        [names, syms, pieA, pieH, isProto, extBefore, extAfter, ext.y === undefined, Object.isSealed(sealed), sealed.s].join("|");
    "#;
    let out = rt.eval_script(realm, src, false).unwrap();
    assert_eq!(
        rt.format_value(out),
        "a,b,hidden|1|true|false|true|true|false|true|true|20"
    );
}

#[test]
fn weak_map_and_weak_set_reclaim_dead_keys() {
    let mut rt = make_rt();
    let realm = rt.default_realm();
    rt.set_stress_gc(false);

    let out = rt
        .eval_script(
            realm,
            r#"
            globalThis.wm = new WeakMap();
            globalThis.ws = new WeakSet();
            globalThis.liveKey = { id: "live" };
            globalThis.wm.set(globalThis.liveKey, { payload: 777 });
            globalThis.ws.add(globalThis.liveKey);
            for (let i = 0; i < 40; i++) {
                const dead = { idx: i };
                globalThis.wm.set(dead, { big: "value-" + i });
                globalThis.ws.add(dead);
            }
            globalThis.wm.get(globalThis.liveKey).payload + (globalThis.ws.has(globalThis.liveKey) ? 1 : 0);
            "#,
            false,
        )
        .unwrap();
    assert_eq!(rt.format_value(out), "778");

    let before = rt.heap.total_live_allocations();
    rt.collect_garbage();
    let after = rt.heap.total_live_allocations();
    assert!(
        after < before,
        "expected WeakMap/WeakSet dead keys & values to be collected (before={before}, after={after})"
    );

    let check = rt
        .eval_script(
            realm,
            "globalThis.wm.get(globalThis.liveKey).payload + (globalThis.ws.has(globalThis.liveKey) ? 1 : 0);",
            false,
        )
        .unwrap();
    assert_eq!(rt.format_value(check), "778");
}

#[test]
fn proxy_and_reflect_traps_and_revocable() {
    let mut rt = make_rt();
    let realm = rt.default_realm();
    let src = r#"
        const raw = { a: 10, b: 20 };
        const log = [];
        const p = new Proxy(raw, {
            get(target, prop, receiver) {
                log.push("get:" + prop);
                return prop in target ? Reflect.get(target, prop, receiver) * 2 : -1;
            },
            set(target, prop, value, receiver) {
                log.push("set:" + prop);
                return Reflect.set(target, prop, value + 1, receiver);
            },
            has(target, prop) {
                if (prop === "secret") return false;
                return Reflect.has(target, prop);
            },
            deleteProperty(target, prop) {
                log.push("del:" + prop);
                return Reflect.deleteProperty(target, prop);
            },
        });
        const ga = p.a;
        const gm = p.missing;
        p.c = 4;
        const hc = "c" in p;
        const hs = "secret" in p;
        delete p.b;

        const fnProxy = new Proxy((x, y) => x + y, {
            apply(target, thisArg, args) {
                return Reflect.apply(target, thisArg, args) * 10;
            }
        });
        const applied = fnProxy(2, 3);

        const rev = Proxy.revocable({ k: 1 }, {});
        const beforeRev = rev.proxy.k;
        rev.revoke();
        let revokedThrew = false;
        try {
            rev.proxy.k;
        } catch (e) {
            revokedThrew = (e instanceof TypeError);
        }

        [ga, gm, raw.c, hc, hs, "b" in raw, applied, beforeRev, revokedThrew, log.join(",")].join("|");
    "#;
    let out = rt.eval_script(realm, src, false).unwrap();
    assert_eq!(
        rt.format_value(out),
        "20|-1|5|true|false|false|50|1|true|get:a,get:missing,set:c,del:b"
    );
    assert!(matches!(
        rt.eval_script(realm, "new WeakMap().set(123, 'x')", false),
        Err(VmError::Throw(_))
    ));
}
