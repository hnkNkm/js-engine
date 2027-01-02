use js_vm::{BufferHostHooks, JsValue, RealmId, Runtime};

fn make_rt(stress: bool) -> Runtime {
    let mut rt = Runtime::new(Box::new(BufferHostHooks::default()));
    rt.set_stress_gc(stress);
    rt
}

fn eval_string(rt: &mut Runtime, realm: RealmId, src: &str) -> String {
    let val = match rt.eval_script(realm, src, false) {
        Ok(v) => v,
        Err(e) => panic!("eval failed: {}\nsource:\n{src}", rt.format_error(&e)),
    };
    rt.format_value(val)
}

fn assert_all_true(stress: bool, src: &str, count: usize) {
    let mut rt = make_rt(stress);
    let realm = rt.default_realm();
    let out = eval_string(&mut rt, realm, src);
    let expected = vec!["true"; count].join("|");
    assert_eq!(out, expected, "stress={stress}");
}

#[test]
fn proxy_traps_and_reflect_forwarding() {
    let src = r#"
        const log = [];
        const target = { a: 1 };
        const handler = {
            get(t, k, r) { log.push("get"); return Reflect.get(t, k, r); },
            set(t, k, v, r) { log.push("set"); return Reflect.set(t, k, v, r); },
            has(t, k) { log.push("has"); return Reflect.has(t, k); },
            deleteProperty(t, k) { log.push("del"); return Reflect.deleteProperty(t, k); },
            ownKeys(t) { log.push("ownKeys"); return Reflect.ownKeys(t); },
            getOwnPropertyDescriptor(t, k) { log.push("gopd"); return Reflect.getOwnPropertyDescriptor(t, k); },
            defineProperty(t, k, d) { log.push("def"); return Reflect.defineProperty(t, k, d); },
            getPrototypeOf(t) { log.push("gpo"); return Reflect.getPrototypeOf(t); },
            setPrototypeOf(t, p) { log.push("spo"); return Reflect.setPrototypeOf(t, p); },
            isExtensible(t) { log.push("ext"); return Reflect.isExtensible(t); },
            preventExtensions(t) { log.push("pext"); return Reflect.preventExtensions(t); },
        };
        const p = new Proxy(target, handler);
        const results = [];
        results.push(Reflect.get(p, "a") === 1);
        results.push(Reflect.set(p, "b", 2) === true && target.b === 2);
        results.push(Reflect.has(p, "b") === true);
        results.push(Reflect.deleteProperty(p, "b") === true && !("b" in target));
        results.push(Reflect.ownKeys(p).indexOf("a") >= 0);
        results.push(Reflect.getOwnPropertyDescriptor(p, "a").value === 1);
        results.push(Reflect.defineProperty(p, "c", { value: 3, writable: true, enumerable: true, configurable: true }) === true && target.c === 3);
        results.push(Reflect.getPrototypeOf(p) === Object.prototype);
        const np = { mark: 1 };
        results.push(Reflect.setPrototypeOf(p, np) === true && Object.getPrototypeOf(target) === np);
        results.push(Reflect.isExtensible(p) === true);
        results.push(Reflect.preventExtensions(p) === true && Reflect.isExtensible(target) === false);
        const wanted = ["get", "set", "has", "del", "ownKeys", "gopd", "def", "gpo", "spo", "ext", "pext"];
        let trapsHit = true;
        for (let i = 0; i < wanted.length; i++) {
            if (log.indexOf(wanted[i]) < 0) trapsHit = false;
        }
        results.push(trapsHit);

        // Receiver-aware get and set
        const accTarget = { get x() { return this.v; } };
        const receiver = { v: 41 };
        results.push(Reflect.get(new Proxy(accTarget, {}), "x", receiver) === 41);
        const recvObj = {};
        const baseObj = {};
        results.push(Reflect.set(baseObj, "k", 7, recvObj) === true && recvObj.k === 7 && baseObj.k === undefined);

        // Callable and constructible proxy targets
        let fnProxy;
        const fnTarget = function (a, b) { return this.base + a + b; };
        fnProxy = new Proxy(fnTarget, {
            apply(t, thisArg, args) { return Reflect.apply(t, thisArg, args) + 1; },
            construct(t, args, newTarget) {
                return { sum: args[0] + args[1], nt: newTarget };
            },
        });
        results.push(Reflect.apply(fnProxy, { base: 10 }, [2, 3]) === 16);
        const made = new fnProxy(4, 5);
        results.push(made.sum === 9 && made.nt === fnProxy);
        function OtherCtor() {}
        const reflected = Reflect.construct(fnProxy, [4, 5], OtherCtor);
        results.push(reflected.sum === 9 && reflected.nt === OtherCtor);

        // Null/undefined traps fall back to target behavior
        const t2 = { x: 1 };
        const p2 = new Proxy(t2, {
            get: null, set: undefined, has: null, deleteProperty: null,
            ownKeys: null, getOwnPropertyDescriptor: null, defineProperty: undefined,
            getPrototypeOf: null, setPrototypeOf: null, isExtensible: null,
            preventExtensions: null, apply: null, construct: undefined,
        });
        p2.y = 2;
        results.push(p2.x === 1 && p2.y === 2 && ("y" in p2));
        results.push(delete p2.y && !("y" in p2) && t2.y === undefined);
        results.push(Reflect.ownKeys(p2).indexOf("x") >= 0);
        results.push(Reflect.getPrototypeOf(p2) === Object.prototype);
        results.push(Reflect.setPrototypeOf(p2, Object.prototype) === true);
        results.push(Reflect.isExtensible(p2) === true);
        results.push(Reflect.defineProperty(p2, "z", { value: 3, writable: true, enumerable: true, configurable: true }) === true && p2.z === 3);
        results.push(Reflect.getOwnPropertyDescriptor(p2, "x").value === 1);
        results.push(Reflect.apply(new Proxy(function (n) { return n + 1; }, {}), undefined, [1]) === 2);
        const constructed = Reflect.construct(new Proxy(function (n) { this.n = n; }, {}), [5]);
        results.push(constructed.n === 5);
        results.join("|");
    "#;
    assert_all_true(false, src, 27);
    assert_all_true(true, src, 27);
}

#[test]
fn proxy_invariants_enforced() {
    let src = r#"
        function throwsType(fn) {
            try { fn(); return false; } catch (e) { return e.name === "TypeError" || (e instanceof TypeError); }
        }
        const results = [];
        const t = {};
        Object.defineProperty(t, "fix", { value: 1, writable: false, configurable: false, enumerable: true });
        Object.defineProperty(t, "cfg", { value: 2, writable: true, configurable: true, enumerable: true });

        // get invariants
        results.push(throwsType(function () { return new Proxy(t, { get() { return 99; } }).fix; }));
        results.push(new Proxy(t, { get() { return 1; } }).fix === 1);
        const tSetterOnly = {};
        Object.defineProperty(tSetterOnly, "s", { set(v) {}, configurable: false, enumerable: true });
        results.push(throwsType(function () { return new Proxy(tSetterOnly, { get() { return 5; } }).s; }));
        results.push(new Proxy(tSetterOnly, { get() { return undefined; } }).s === undefined);

        // set invariants
        results.push(throwsType(function () { return Reflect.set(new Proxy(t, { set() { return true; } }), "fix", 2); }));
        const nt = {};
        Object.preventExtensions(nt);
        results.push(throwsType(function () { return Reflect.set(new Proxy(nt, { set() { return true; } }), "x", 1); }));
        const tNoSetter = {};
        Object.defineProperty(tNoSetter, "a", { get() { return 1; }, configurable: false, enumerable: true });
        results.push(throwsType(function () { return Reflect.set(new Proxy(tNoSetter, { set() { return true; } }), "a", 2); }));

        // has invariants
        results.push(throwsType(function () { return Reflect.has(new Proxy(t, { has() { return false; } }), "fix"); }));
        const nt2 = { cfg: 1 };
        Object.preventExtensions(nt2);
        results.push(throwsType(function () { return Reflect.has(new Proxy(nt2, { has() { return false; } }), "cfg"); }));

        // deleteProperty invariants
        results.push(throwsType(function () { return Reflect.deleteProperty(new Proxy(t, { deleteProperty() { return true; } }), "fix"); }));

        // ownKeys invariants
        results.push(throwsType(function () { return Reflect.ownKeys(new Proxy(t, { ownKeys() { return ["cfg"]; } })); }));
        results.push(throwsType(function () { return Reflect.ownKeys(new Proxy(t, { ownKeys() { return ["cfg", "cfg", "fix"]; } })); }));
        results.push(throwsType(function () { return Reflect.ownKeys(new Proxy(t, { ownKeys() { return [1, "fix"]; } })); }));
        results.push(throwsType(function () { return Reflect.ownKeys(new Proxy(t, { ownKeys() { return 5; } })); }));
        const nto = { a: 1 };
        Object.preventExtensions(nto);
        results.push(throwsType(function () { return Reflect.ownKeys(new Proxy(nto, { ownKeys() { return ["a", "b"]; } })); }));
        results.push(Reflect.ownKeys(new Proxy(nto, { ownKeys() { return ["a"]; } })).join(",") === "a");

        // getOwnPropertyDescriptor invariants
        results.push(throwsType(function () { return Reflect.getOwnPropertyDescriptor(new Proxy(t, { getOwnPropertyDescriptor() { return undefined; } }), "fix"); }));
        results.push(throwsType(function () {
            return Reflect.getOwnPropertyDescriptor(new Proxy(t, {
                getOwnPropertyDescriptor() { return { value: 2, writable: false, enumerable: true, configurable: false }; }
            }), "fix");
        }));
        results.push(throwsType(function () {
            return Reflect.getOwnPropertyDescriptor(new Proxy(t, {
                getOwnPropertyDescriptor() { return { value: 1, writable: false, enumerable: true, configurable: true }; }
            }), "fix");
        }));
        const tCfg = { x: 1 };
        results.push(throwsType(function () {
            return Reflect.getOwnPropertyDescriptor(new Proxy(tCfg, {
                getOwnPropertyDescriptor() { return { value: 1, writable: false, enumerable: true, configurable: false }; }
            }), "x");
        }));
        const nto2 = { a: 1 };
        Object.preventExtensions(nto2);
        results.push(throwsType(function () { return Reflect.getOwnPropertyDescriptor(new Proxy(nto2, { getOwnPropertyDescriptor() { return undefined; } }), "a"); }));
        results.push(Reflect.getOwnPropertyDescriptor(new Proxy(t, {
            getOwnPropertyDescriptor() { return { value: 1, writable: false, enumerable: true, configurable: false }; }
        }), "fix").value === 1);

        // defineProperty invariants
        const ne = {};
        Object.preventExtensions(ne);
        results.push(throwsType(function () { return Reflect.defineProperty(new Proxy(ne, { defineProperty() { return true; } }), "x", { value: 1 }); }));
        results.push(throwsType(function () { return Reflect.defineProperty(new Proxy(t, { defineProperty() { return true; } }), "fix", { value: 2 }); }));
        results.push(Reflect.defineProperty(new Proxy(t, { defineProperty() { return false; } }), "fix", { value: 1 }) === false);
        const tNew = {};
        results.push(throwsType(function () { return Reflect.defineProperty(new Proxy(tNew, { defineProperty() { return true; } }), "x", { value: 1, configurable: false }); }));
        results.push(throwsType(function () { return Reflect.defineProperty(new Proxy(tCfg, { defineProperty() { return true; } }), "x", { configurable: false }); }));

        // isExtensible / preventExtensions invariants
        results.push(throwsType(function () { return Reflect.isExtensible(new Proxy({}, { isExtensible() { return false; } })); }));
        results.push(Reflect.isExtensible(new Proxy({}, { isExtensible() { return true; } })) === true);
        results.push(throwsType(function () { return Reflect.preventExtensions(new Proxy({}, { preventExtensions() { return true; } })); }));
        results.push(Reflect.preventExtensions(new Proxy({}, { preventExtensions() { return false; } })) === false);
        const tPext = {};
        const pPext = new Proxy(tPext, { preventExtensions(t) { Reflect.preventExtensions(t); return true; } });
        results.push(Reflect.preventExtensions(pPext) === true && Reflect.isExtensible(tPext) === false);

        // getPrototypeOf / setPrototypeOf invariants
        const np = {};
        Object.preventExtensions(np);
        const otherProto = {};
        results.push(throwsType(function () { return Reflect.getPrototypeOf(new Proxy(np, { getPrototypeOf() { return otherProto; } })); }));
        results.push(Reflect.getPrototypeOf(new Proxy(np, { getPrototypeOf(t) { return Reflect.getPrototypeOf(t); } })) === Object.prototype);
        results.push(throwsType(function () { return Reflect.setPrototypeOf(new Proxy(np, { setPrototypeOf() { return true; } }), otherProto); }));
        const np3 = {};
        Object.preventExtensions(np3);
        results.push(Reflect.setPrototypeOf(new Proxy(np3, {}), otherProto) === false);

        // apply / construct target checks and construct result check
        results.push(throwsType(function () { return Reflect.apply(new Proxy({}, { apply() { return 1; } }), undefined, []); }));
        results.push(throwsType(function () { return Reflect.construct(new Proxy(Math.max, { construct() { return {}; } }), []); }));
        const ctorProxy = new Proxy(function () {}, { construct() { return 1; } });
        results.push(throwsType(function () { return new ctorProxy(); }));
        results.join("|");
    "#;
    assert_all_true(false, src, 39);
    assert_all_true(true, src, 39);
}

#[test]
fn proxy_revocation_invalidates_reflect_and_object_operations() {
    let src = r#"
        const rev = Proxy.revocable(function () {}, {});
        const proxy = rev.proxy;
        rev.revoke();
        function throwsType(fn) {
            try { fn(); return false; } catch (e) { return e.name === "TypeError" || (e instanceof TypeError); }
        }
        const ops = [
            function () { return Reflect.get(proxy, "x"); },
            function () { return Reflect.set(proxy, "x", 1); },
            function () { return Reflect.has(proxy, "x"); },
            function () { return Reflect.deleteProperty(proxy, "x"); },
            function () { return Reflect.ownKeys(proxy); },
            function () { return Reflect.getOwnPropertyDescriptor(proxy, "x"); },
            function () { return Reflect.defineProperty(proxy, "x", { value: 1 }); },
            function () { return Reflect.getPrototypeOf(proxy); },
            function () { return Reflect.setPrototypeOf(proxy, null); },
            function () { return Reflect.isExtensible(proxy); },
            function () { return Reflect.preventExtensions(proxy); },
            function () { return Reflect.apply(proxy, null, []); },
            function () { return Reflect.construct(proxy, []); },
            function () { return Object.keys(proxy); },
            function () { return Object.getOwnPropertyDescriptor(proxy, "x"); },
            function () { return Object.isExtensible(proxy); },
        ];
        const results = [];
        for (let i = 0; i < ops.length; i++) results.push(throwsType(ops[i]));
        results.join("|");
    "#;
    assert_all_true(false, src, 16);
    assert_all_true(true, src, 16);
}

#[test]
fn proxy_object_enumeration_assign_and_json() {
    let src = r#"
        const sym = Symbol("s");
        const base = { a: 1, b: 2 };
        Object.defineProperty(base, "hidden", { value: 3, enumerable: false });
        const logs = [];
        const handler = {
            ownKeys(t) { logs.push("ownKeys"); return ["a", "virtual", sym, "hidden"]; },
            getOwnPropertyDescriptor(t, k) {
                logs.push("gopd:" + String(k));
                if (k === "virtual") return { value: 9, writable: true, enumerable: true, configurable: true };
                if (k === sym) return { value: "S", writable: true, enumerable: true, configurable: true };
                return Reflect.getOwnPropertyDescriptor(t, k);
            },
            get(t, k, r) {
                logs.push("get:" + String(k));
                if (k === "a") return 10;
                if (k === "virtual") return 99;
                if (k === sym) return "S";
                return Reflect.get(t, k, r);
            },
            set(t, k, v, r) { logs.push("set:" + String(k)); return Reflect.set(t, k, v, r); },
            deleteProperty(t, k) { logs.push("del:" + String(k)); return Reflect.deleteProperty(t, k); },
            defineProperty(t, k, d) { logs.push("def:" + String(k)); return Reflect.defineProperty(t, k, d); },
            isExtensible(t) { logs.push("ext"); return Reflect.isExtensible(t); },
        };
        const p = new Proxy(base, handler);
        const results = [];
        results.push(Object.keys(p).join(",") === "a,virtual");
        results.push(Object.values(p).join(",") === "10,99");
        results.push(Object.entries(p).map(function (e) { return e[0] + ":" + e[1]; }).join(",") === "a:10,virtual:99");
        results.push(Object.getOwnPropertyNames(p).join(",") === "a,virtual,hidden");
        results.push(Object.getOwnPropertySymbols(p).length === 1);
        results.push(Object.getOwnPropertyDescriptor(p, "a").value === 1);
        const descs = Object.getOwnPropertyDescriptors(p);
        results.push(Object.keys(descs).join(",") === "a,virtual,hidden");
        results.push(descs.virtual.value === 9 && descs[sym].value === "S");
        results.push(JSON.stringify(p) === "{\"a\":10,\"virtual\":99}");
        const assigned = Object.assign({}, p);
        results.push(assigned.a === 10 && assigned.virtual === 99 && assigned[sym] === "S");
        Object.defineProperty(p, "fresh", { value: 5, writable: true, enumerable: true, configurable: true });
        results.push(base.fresh === 5);
        results.push(delete p.b && !("b" in base));
        results.push(Object.isExtensible(p) === true);
        const joined = logs.join(",");
        results.push(joined.indexOf("ownKeys") >= 0 && joined.indexOf("gopd:virtual") >= 0 && joined.indexOf("get:a") >= 0 && joined.indexOf("def:fresh") >= 0);
        const p2 = new Proxy({}, {
            preventExtensions(t) { Reflect.preventExtensions(t); return true; },
            isExtensible(t) { return Reflect.isExtensible(t); },
        });
        Object.preventExtensions(p2);
        results.push(Object.isExtensible(p2) === false);
        results.join("|");
    "#;
    assert_all_true(false, src, 15);
    assert_all_true(true, src, 15);
}

#[test]
fn structured_clone_transfer_and_detach() {
    let src = r#"
        const results = [];
        const buf = new ArrayBuffer(16);
        const i32 = new Int32Array(buf);
        const u8 = new Uint8Array(buf);
        const dv = new DataView(buf);
        i32[0] = 0x01020304;
        u8[4] = 77;
        const src = { buf: buf, i32: i32, u8: u8, dv: dv };
        const copy = structuredClone(src, { transfer: [buf] });
        results.push(buf.byteLength === 0);
        results.push(i32.length === 0 && i32.byteLength === 0 && i32.byteOffset === 0);
        results.push(dv.byteLength === 0 && dv.byteOffset === 0);
        results.push(ArrayBuffer.isView(i32) === true && ArrayBuffer.isView(dv) === true);
        results.push(copy.buf !== buf && copy.buf.byteLength === 16);
        results.push(copy.i32.length === 4 && copy.i32[0] === 0x01020304);
        results.push(copy.u8[4] === 77 && copy.dv.getUint8(4) === 77);
        results.push(copy.i32.buffer === copy.buf && copy.u8.buffer === copy.buf && copy.dv.buffer === copy.buf);
        copy.i32[0] = 9;
        results.push(copy.u8[0] === 9 && copy.dv.getUint8(0) === 9);
        results.push(copy.u8[4] === 77);

        // Cloning a view whose buffer is transferred preserves its length and bytes
        const b2 = new ArrayBuffer(8);
        const view2 = new Uint16Array(b2);
        view2[0] = 513;
        const viewCopy = structuredClone(view2, { transfer: [b2] });
        results.push(view2.length === 0 && viewCopy.length === 4 && viewCopy[0] === 513 && viewCopy.buffer !== b2);

        // Transferring an unreferenced buffer still detaches the original
        const b3 = new ArrayBuffer(4);
        new Uint8Array(b3)[0] = 5;
        structuredClone(123, { transfer: [b3] });
        results.push(b3.byteLength === 0);

        // Multiple transferred buffers
        const b4 = new ArrayBuffer(4);
        const b5 = new ArrayBuffer(4);
        new Uint8Array(b4)[0] = 11;
        new Uint8Array(b5)[0] = 22;
        const multi = structuredClone({ a: b4, b: b5 }, { transfer: [b4, b5] });
        results.push(b4.byteLength === 0 && b5.byteLength === 0 && multi.a.byteLength === 4 && multi.b.byteLength === 4);
        results.push(new Uint8Array(multi.a)[0] === 11 && new Uint8Array(multi.b)[0] === 22);

        function throwsType(fn) {
            try { fn(); return false; } catch (e) { return e.name === "TypeError" || (e instanceof TypeError); }
        }
        const dup = new ArrayBuffer(4);
        results.push(throwsType(function () { return structuredClone(dup, { transfer: [dup, dup] }); }));
        results.push(throwsType(function () { return structuredClone({}, { transfer: [{}] }); }));
        results.push(throwsType(function () { return structuredClone({}, { transfer: [1] }); }));
        results.push(throwsType(function () { return structuredClone({}, { transfer: [new Uint8Array(2)] }); }));
        results.push(throwsType(function () { return structuredClone({}, { transfer: "nope" }); }));
        results.push(throwsType(function () { return structuredClone({}, 5); }));
        results.push(throwsType(function () { return structuredClone({}, { transfer: [new Proxy(new ArrayBuffer(4), {})] }); }));
        results.join("|");
    "#;
    assert_all_true(false, src, 21);
    assert_all_true(true, src, 21);
}

#[test]
fn structured_clone_errors_preserve_metadata() {
    let src = r#"
        const inner = { n: 1 };
        const err = new TypeError("boom", { cause: inner });
        err.stack = "custom-stack";
        err.code = 42;
        err.meta = { flag: true };
        err.self = err;
        const copy = structuredClone(err);
        const results = [];
        results.push(copy !== err);
        results.push(copy instanceof TypeError && copy.name === "TypeError");
        results.push(copy.message === "boom");
        results.push(copy.stack === "custom-stack");
        results.push(copy.cause !== inner && copy.cause.n === 1);
        results.push(copy.code === 42);
        results.push(copy.meta !== err.meta && copy.meta.flag === true);
        results.push(copy.self === copy);
        results.push(err.cause === inner && err.meta.flag === true);

        const nested = structuredClone({ e: err });
        results.push(nested.e instanceof TypeError && nested.e.message === "boom" && nested.e.cause.n === 1 && nested.e.code === 42);

        const plain = new Error("plain");
        plain.stack = "s2";
        plain.detail = { d: 3 };
        const pcopy = structuredClone(plain);
        results.push(pcopy instanceof Error && !(pcopy instanceof TypeError) && pcopy.message === "plain" && pcopy.stack === "s2" && pcopy.detail.d === 3);

        const agg = new AggregateError([1, 2], "agg", { cause: "why" });
        const acopy = structuredClone(agg);
        results.push(acopy instanceof AggregateError && acopy.message === "agg" && acopy.cause === "why" && acopy.errors.length === 2 && acopy.errors[0] === 1);
        results.join("|");
    "#;
    assert_all_true(false, src, 12);
    assert_all_true(true, src, 12);
}

#[test]
fn structured_clone_builtins_cycles_and_rejections() {
    let src = r#"
        const shared = new ArrayBuffer(8);
        new Uint8Array(shared)[0] = 9;
        const ta = new Int32Array(shared);
        const dv = new DataView(shared);
        const obj = {
            n: 42,
            big: 9007199254740993n,
            d: new Date(1700000000000),
            re: /abc/gi,
            m: new Map([["k", { v: 1 }]]),
            s: new Set([1, 2, 3]),
            buf: shared,
            ta: ta,
            dv: dv,
            undef: undefined,
            nil: null,
            arr: [1, 2],
        };
        obj.self = obj;
        obj.ta2 = obj.ta;
        const c = structuredClone(obj);
        c.m.get("k").v = 999;
        c.arr[0] = 10;
        c.ta2[1] = 7;
        const results = [];
        results.push(c !== obj && c.self === c && c.arr !== obj.arr && c.arr[0] === 10 && obj.arr[0] === 1);
        results.push(c.n === 42 && c.big === 9007199254740993n && c.undef === undefined && c.nil === null);
        results.push(c.d !== obj.d && c.d.getTime() === 1700000000000);
        results.push(c.re !== obj.re && c.re.source === "abc" && c.re.flags === "gi");
        results.push(c.m !== obj.m && c.m.get("k").v === 999 && obj.m.get("k").v === 1);
        results.push(c.s !== obj.s && c.s.size === 3 && c.s.has(2));
        results.push(c.buf !== shared && c.buf.byteLength === 8 && new Uint8Array(shared)[0] === 9 && new Uint8Array(c.buf)[0] === 9);
        results.push(c.ta.buffer === c.buf && c.dv.buffer === c.buf && c.ta2 === c.ta && c.ta.length === 2 && c.ta[0] === 9 && c.ta[1] === 7);
        results.push(c.dv.getUint8(0) === 9);

        // cycles inside Map/Set keys and values
        const mk = {};
        const map = new Map();
        map.set(mk, map);
        const mapCopy = structuredClone(map);
        const copiedKey = Array.from(mapCopy.keys())[0];
        results.push(mapCopy !== map && copiedKey !== mk && mapCopy.get(copiedKey) === mapCopy);
        const setCycle = new Set();
        setCycle.add(setCycle);
        const setCopy = structuredClone(setCycle);
        results.push(setCopy !== setCycle && setCopy.has(setCopy));

        function throwsType(fn) {
            try { fn(); return false; } catch (e) { return e.name === "TypeError" || (e instanceof TypeError); }
        }
        const rejects = [
            function () { return structuredClone(function () {}); },
            function () { return structuredClone(Symbol("s")); },
            function () { return structuredClone({ x: Symbol("s") }); },
            function () { return structuredClone([function () {}]); },
            function () { return structuredClone(new WeakMap()); },
            function () { return structuredClone(new WeakSet()); },
            function () { return structuredClone(new WeakRef({})); },
            function () { return structuredClone(Promise.resolve(1)); },
            function () { return structuredClone(new Proxy({}, {})); },
            function () { return structuredClone(new Map([[Symbol("k"), 1]])); },
            function () { return structuredClone(new Set([function () {}])); },
        ];
        for (let i = 0; i < rejects.length; i++) results.push(throwsType(rejects[i]));
        results.join("|");
    "#;
    assert_all_true(false, src, 22);
    assert_all_true(true, src, 22);
}

#[test]
fn structured_clone_rejects_html_dda_host_value() {
    let mut rt = make_rt(false);
    let realm = rt.default_realm();
    let obj_id = rt.alloc_object(realm);
    assert!(rt.mark_html_dda(obj_id));
    rt.set_global_str(realm, "dda", JsValue::from_object(obj_id));
    let src = r#"
        let ok = false;
        try { structuredClone(dda); } catch (e) { ok = e.name === "TypeError"; }
        ok;
    "#;
    assert_eq!(eval_string(&mut rt, realm, src), "true");
}
