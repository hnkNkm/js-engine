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
fn issue16_class_extends_array_repro_and_basics() {
    for stress_gc in [false, true] {
        let mut rt = make_rt(stress_gc);
        let realm = rt.default_realm();
        let out = eval_string(
            &mut rt,
            realm,
            r#"
            const err = (fn) => { try { fn(); return "no"; } catch (e) { return e.name; } };
            const out = [];

            class A extends Array { sum() { return this.reduce((a, b) => a + b, 0); } }
            const a = new A(1, 2, 3);
            out.push(a instanceof A);
            out.push(typeof a.sum);
            out.push(Array.isArray(a));
            out.push(a instanceof Array);
            out.push(a.length);
            out.push(a[0], a[1], a[2], a.sum());
            out.push(a.constructor === A);
            out.push(Object.getPrototypeOf(a) === A.prototype);
            out.push(Object.getPrototypeOf(A.prototype) === Array.prototype);
            out.push(Object.getPrototypeOf(A) === Array);
            out.push("sum" in a);
            out.push(typeof Reflect.get(a, "sum"));
            out.push(Reflect.getPrototypeOf(a) === A.prototype);
            out.push(a.join(","));
            out.push(a.map((x) => x * 2).join(","));
            out.push(a.slice(1).join(","));
            out.push(a.filter((x) => x > 1).join(","));
            out.push(a.concat([4]).join(","));
            out.push(a.reduce((x, y) => x + y, 0));

            const h = new A(3);
            out.push(h.length, 0 in h, h[0] === undefined, h instanceof A, Array.isArray(h));
            const z = new A();
            out.push(z.length, z instanceof A);

            class E extends Array {
                constructor(...args) {
                    super(...args);
                    this.extra = 42;
                }
                sum() { return this.reduce((a, b) => a + b, 0); }
            }
            const e = new E(4, 5);
            out.push(e instanceof E, e.length, e.extra, e.sum());
            out.push(Object.getPrototypeOf(e) === E.prototype);
            const sp = new E(...[6, 7]);
            out.push(sp.length, sp[0], sp[1], sp.extra);

            class F extends Array {
                tag = "field";
                constructor(...args) { super(...args); }
            }
            const f = new F(8, 9);
            out.push(f.tag, f.length, f[1], f instanceof F);

            // Normal Array construction and non-Array classes are unchanged.
            const plain = new Array(1, 2, 3);
            const holey = new Array(3);
            const called = Array(4, 5);
            out.push(plain instanceof Array, plain instanceof A, plain.length, plain.join(","));
            out.push(holey.length, 0 in holey, holey instanceof Array);
            out.push(called.length, called.join(","), called instanceof Array);
            class Plain { constructor(v) { this.v = v; } }
            const p = new Plain(11);
            out.push(p instanceof Plain, Object.getPrototypeOf(p) === Plain.prototype, p.v);

            // super.method() calls through Array.prototype with subclass species.
            class SM extends Array {
                inc() { return super.map((x) => x + 1); }
            }
            const sm = new SM(1, 2, 3);
            const inc = sm.inc();
            out.push(inc instanceof SM, inc.join(","));

            // Derived return rules still apply.
            out.push(err(() => { new (class extends Array { constructor() { return 5; } })(); }));
            out.push(err(() => { new (class extends Array { constructor() {} })(); }));
            const retObj = new (class extends Array {
                constructor() { super(1, 2); return { x: 9 }; }
            })();
            out.push(retObj.x, retObj instanceof Array);
            const retArr = new (class extends Array {
                constructor() { return [7, 8]; }
            })();
            out.push(Array.isArray(retArr), retArr instanceof Array, retArr.join(","));

            out.join("|");
            "#,
        );
        rt.collect_garbage();
        assert_eq!(
            out,
            "true|function|true|true|3|1|2|3|6|true|true|true|true|true|function|true|\
             1,2,3|2,4,6|2,3|2,3|1,2,3,4|6|\
             3|false|true|true|true|0|true|\
             true|2|42|9|true|2|6|7|42|\
             field|2|9|true|\
             true|false|3|1,2,3|3|false|true|2|4,5|true|\
             true|true|11|true|2,3,4|\
             TypeError|ReferenceError|9|false|true|true|7,8",
            "stress_gc={stress_gc}"
        );
    }
}

#[test]
fn issue16_array_subclass_nested_species_and_reflect_construct() {
    for stress_gc in [false, true] {
        let mut rt = make_rt(stress_gc);
        let realm = rt.default_realm();
        let out = eval_string(
            &mut rt,
            realm,
            r#"
            const err = (fn) => { try { fn(); return "no"; } catch (e) { return e.name; } };
            const out = [];

            class A extends Array { sum() { return this.reduce((a, b) => a + b, 0); } }
            class B extends A {}
            const b = new B(4, 5, 6);
            out.push(b instanceof B, b instanceof A, b instanceof Array, Array.isArray(b));
            out.push(b.length, b[0], b[2], b.sum());
            out.push(Object.getPrototypeOf(b) === B.prototype);
            out.push(Object.getPrototypeOf(B.prototype) === A.prototype);
            out.push(Object.getPrototypeOf(B) === A);
            out.push(b.constructor === B);
            const bm = b.map((x) => x + 1);
            out.push(bm instanceof B, bm.join(","));
            out.push(b.slice(1) instanceof B, b.slice(1).join(","));

            class B2 extends A {
                constructor(...args) {
                    super(...args);
                    this.k = 3;
                }
            }
            const b2 = new B2(7, 8);
            out.push(b2 instanceof B2, b2 instanceof A, b2.length, b2.k, b2.sum());

            // Array[Symbol.species] and subclass species behavior.
            out.push(Array[Symbol.species] === Array);
            const ad = Object.getOwnPropertyDescriptor(Array, Symbol.species);
            out.push(ad.enumerable, ad.configurable, typeof ad.get, ad.set === undefined);
            out.push(A[Symbol.species] === A, B[Symbol.species] === B);
            class T extends Array {}
            out.push(T[Symbol.species] === T);
            const base = () => new T(1, 2, 3);
            const tMap = base().map((x) => x * 2);
            const tSlice = base().slice(1);
            const tFilter = base().filter((x) => x > 1);
            const tConcat = base().concat([4]);
            const spliceSource = base();
            const tSplice = spliceSource.splice(1, 1, 9);
            const tRev = base().toReversed();
            const tSort = base().toSorted();
            const tSpliced = base().toSpliced(1, 1, 7);
            const tWith = base().with(0, 5);
            out.push(tMap instanceof T, tMap.join(","));
            out.push(tSlice instanceof T, tSlice.join(","));
            out.push(tFilter instanceof T, tFilter.join(","));
            out.push(tConcat instanceof T, tConcat.join(","));
            out.push(tSplice instanceof T, tSplice.join(","), spliceSource.join(","));
            out.push(tRev instanceof T, tRev.join(","));
            out.push(tSort instanceof T, tSort.join(","));
            out.push(tSpliced instanceof T, tSpliced.join(","));
            out.push(tWith instanceof T, tWith.join(","));

            class S extends Array {
                static get [Symbol.species]() { return Array; }
            }
            const s = new S(1, 2, 3);
            const sm = s.map((x) => x * 2);
            const ss = s.slice(1);
            out.push(sm instanceof Array, sm instanceof S, sm.join(","));
            out.push(ss instanceof Array, ss instanceof S, ss.join(","));
            class NSpec extends Array {
                static get [Symbol.species]() { return null; }
            }
            const ns = new NSpec(1, 2).map((x) => x);
            out.push(ns instanceof Array, ns instanceof NSpec, ns.join(","));
            class BadSpec extends Array {
                static get [Symbol.species]() { return 42; }
            }
            out.push(err(() => new BadSpec(1, 2).map((x) => x)));
            const cu = new T(1, 2);
            cu.constructor = undefined;
            const cum = cu.map((x) => x);
            out.push(cum instanceof Array, cum instanceof T, cum.join(","));

            // Array.of / Array.from honor the receiver constructor.
            const ofT = T.of(4, 5);
            const fromT = T.from([6, 7]);
            out.push(ofT instanceof T, ofT.join(","), fromT instanceof T, fromT.join(","));
            out.push(Array.of(1, 2) instanceof Array, Array.from([1, 2]) instanceof Array);

            // Reflect.construct honors an explicit newTarget.
            const ra = Reflect.construct(Array, [1, 2, 3], A);
            out.push(
                ra instanceof A,
                Array.isArray(ra),
                ra.join(","),
                Object.getPrototypeOf(ra) === A.prototype,
                ra.sum()
            );
            const rb = Reflect.construct(Array, [4, 5], B);
            out.push(rb instanceof B, rb instanceof A, rb.sum());
            const rc = Reflect.construct(A, [6, 7], B);
            out.push(rc instanceof B, rc instanceof A, rc.length, rc.sum());

            // super property access and non-constructor heritage errors.
            class D extends Array {
                foo() { return super.map((x) => x * 2); }
            }
            const d = new D(1, 2);
            const dm = d.foo();
            out.push(dm instanceof D, dm.join(","), "map" in d, typeof Reflect.get(d, "map"));
            out.push(err(() => { class X extends undefined {} }));
            out.push(err(() => { class X extends 5 {} }));
            out.push(err(() => { class X extends (() => {}) {} }));

            out.join("|");
            "#,
        );
        rt.collect_garbage();
        assert_eq!(
            out,
            "true|true|true|true|3|4|6|15|true|true|true|true|true|5,6,7|true|5,6|\
             true|true|2|3|15|\
             true|false|true|function|true|true|true|true|\
             true|2,4,6|true|2,3|true|2,3|true|1,2,3,4|true|2|1,9,3|true|3,2,1|\
             true|1,2,3|true|1,7,3|true|5,2,3|\
             true|false|2,4,6|true|false|2,3|\
             true|false|1,2|TypeError|true|false|1,2|\
             true|4,5|true|6,7|true|true|\
             true|true|1,2,3|true|6|true|true|9|true|true|2|13|\
             true|2,4|true|function|TypeError|TypeError|TypeError",
            "stress_gc={stress_gc}"
        );
    }
}

#[test]
fn issue16_class_extends_null_prototypes_and_construction() {
    for stress_gc in [false, true] {
        let mut rt = make_rt(stress_gc);
        let realm = rt.default_realm();
        let out = eval_string(
            &mut rt,
            realm,
            r#"
            const err = (fn) => { try { fn(); return "no"; } catch (e) { return e.name; } };
            const out = [];

            class N extends null {
                constructor() { return Object.create(new.target.prototype); }
            }
            out.push(Object.getPrototypeOf(N.prototype) === null);
            out.push(N.prototype.constructor === N);
            out.push(Object.getPrototypeOf(N) === Function.prototype);
            const n = new N();
            out.push(n instanceof N, Object.getPrototypeOf(n) === N.prototype);
            out.push(Object.create(N.prototype) instanceof N);
            out.push(N instanceof Function, N instanceof Object);

            class Nm extends null {
                constructor() { return Object.create(new.target.prototype); }
                m() { return 17; }
            }
            out.push(new Nm().m(), new Nm() instanceof Nm);

            class N2 extends null {}
            out.push(err(() => new N2()));
            class N3 extends null { constructor() { super(); } }
            out.push(err(() => new N3()));
            class N4 extends null { constructor() { return {}; } }
            const n4 = new N4();
            out.push(n4 instanceof N4, Object.getPrototypeOf(n4) === Object.prototype);
            class N5 extends null { constructor() { return 5; } }
            out.push(err(() => new N5()));
            class N6 extends null { constructor() {} }
            out.push(err(() => new N6()));
            class N7 extends null { constructor() { this.x = 1; } }
            out.push(err(() => new N7()));

            class M extends N { constructor() { return super(); } }
            const m = new M();
            out.push(m instanceof M, m instanceof N, Object.getPrototypeOf(m) === M.prototype);
            out.push(Object.getPrototypeOf(M.prototype) === N.prototype);
            out.push(Object.getPrototypeOf(N.prototype) === null);
            out.push(Object.getPrototypeOf(M) === N);
            class M2 extends N {}
            const m2 = new M2();
            out.push(m2 instanceof M2, m2 instanceof N, Object.getPrototypeOf(m2) === M2.prototype);
            out.push(Object.getPrototypeOf(M2) === N, Object.getPrototypeOf(M2.prototype) === N.prototype);

            out.push(err(() => { class X extends undefined {} }));
            out.push(err(() => { class X extends 5 {} }));
            out.push(err(() => { class X extends (() => {}) {} }));
            out.join("|");
            "#,
        );
        rt.collect_garbage();
        assert_eq!(
            out,
            "true|true|true|true|true|true|true|true|\
             17|true|TypeError|TypeError|false|true|TypeError|ReferenceError|ReferenceError|\
             true|true|true|true|true|true|\
             true|true|true|true|true|\
             TypeError|TypeError|TypeError",
            "stress_gc={stress_gc}"
        );
    }
}

#[test]
fn issue16_class_extends_array_and_null_stress_gc() {
    for stress_gc in [false, true] {
        let mut rt = make_rt(stress_gc);
        let realm = rt.default_realm();
        let out = eval_string(
            &mut rt,
            realm,
            r#"
            class A extends Array { sum() { return this.reduce((a, b) => a + b, 0); } }
            class B extends A {}
            class N extends null { constructor() { return Object.create(new.target.prototype); } }
            class M extends N { constructor() { return super(); } }
            let ok = true;
            let total = 0;
            for (let i = 0; i < 150; i++) {
                const a = new A(i, i + 1, i + 2);
                if (!(a instanceof A) || !Array.isArray(a) || a.sum() !== 3 * i + 3) ok = false;
                const b = new B(i, i + 1);
                if (!(b instanceof B) || !(b instanceof A) || b.sum() !== 2 * i + 1) ok = false;
                const mapped = b.map((x) => x * 2);
                if (!(mapped instanceof B) || mapped[0] !== 2 * i || mapped[1] !== 2 * (i + 1)) ok = false;
                const sliced = a.slice(1);
                if (!(sliced instanceof A) || sliced.length !== 2) ok = false;
                const n = new N();
                if (!(n instanceof N) || Object.getPrototypeOf(n) !== N.prototype) ok = false;
                const m = new M();
                if (!(m instanceof M) || !(m instanceof N)) ok = false;
                if (Object.getPrototypeOf(N.prototype) !== null) ok = false;
                total += a.length + b.length + mapped.length + sliced.length;
            }
            ok + ":" + total;
            "#,
        );
        rt.collect_garbage();
        assert_eq!(out, "true:1350", "stress_gc={stress_gc}");
    }
}
