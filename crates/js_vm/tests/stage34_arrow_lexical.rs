use js_vm::{BufferHostHooks, JsValue, RealmId, Runtime};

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

#[test]
fn issue_11_exact_repros() {
    for stress_gc in [false, true] {
        let mut rt = make_rt(stress_gc);
        let realm = rt.default_realm();
        let out = eval_string(
            &mut rt,
            realm,
            r#"
            // 1. Escaped arrow function `this`
            function makeThis() { return () => this; }
            var o = { k: 42 };
            const r1 = makeThis.call(o)() === o;

            // 2. Class constructor arrow callback
            class Base { constructor(a) { this.api = a; } N(x) { return x; } }
            class Sub extends Base {
                constructor(a) {
                    super(a);
                    this.cb = () => this.N("ok");
                }
            }
            const r2 = new Sub({}).cb();

            // 3. Nested arrow function
            var obj = { v: 99, make() { return () => () => this.v; } };
            const r3 = obj.make()()();

            // 4. Class field initializer arrow
            class F { x = 7; cb = () => this.x; }
            const r4 = new F().cb();

            // 5. Arrow created before super() and called after super()
            class B2 { constructor() { this.b = 1; } }
            class D2 extends B2 {
                constructor() { const f = () => this.b; super(); this.f = f; }
            }
            const r5 = new D2().f();

            // 6. Escaped arrow `new.target`
            function Ctor() { this.getNT = () => new.target; }
            const r6 = new Ctor().getNT() === Ctor;

            // 7. Escaped arrow `super.foo()`
            class A { foo() { return "A_FOO"; } }
            class B extends A { makeSuper() { return () => super.foo(); } }
            const r7 = new B().makeSuper()();

            [r1, r2, r3, r4, r5, r6, r7].join("|");
            "#,
        );
        assert_eq!(out, "true|ok|99|7|1|true|A_FOO", "stress_gc={stress_gc}");
    }
}

#[test]
fn lexical_this_nested_fields_methods_getters_static_blocks_and_escaped() {
    for stress_gc in [false, true] {
        let mut rt = make_rt(stress_gc);
        let realm = rt.default_realm();
        let out = eval_string(
            &mut rt,
            realm,
            r#"
            const out = [];

            // Nested arrows and escaped after outer returns.
            function makeNested() {
                return () => () => () => this.tag;
            }
            out.push(makeNested.call({ tag: "nested" })()()());

            // Arrow inside arrow inside method; .call/.apply/.bind ignore receiver.
            const holder = {
                value: 11,
                make() { return () => () => this.value; },
            };
            const arrow = holder.make()();
            out.push(arrow());
            out.push(arrow.call({ value: 1 }));
            out.push(arrow.apply({ value: 2 }, []));
            out.push(arrow.bind({ value: 3 })());

            // Class field initializer arrows (instance and static), methods,
            // getters/setters and static blocks.
            class Base {
                constructor() { this.base = "B"; }
                get label() { return "base:" + this.base; }
                set label(v) { this._label = v; }
                method() { return () => this.base; }
                static sbase() { return "SB"; }
            }
            class Derived extends Base {
                field = 5;
                cb = () => this.field;
                nested = () => () => this.field + 1;
                static sfield = 9;
                static scb = () => this.sfield;
                static { this.blockThis = () => this; this.blockField = this.sfield; }
                get getterArrow() { return () => this.field; }
                set setterArrow(v) { this._set = () => v; }
            }
            const d = new Derived();
            out.push(d.cb());
            out.push(d.nested()());
            out.push(d.method()());
            out.push(d.getterArrow());
            d.setterArrow = 21;
            out.push(d._set());
            out.push(Derived.scb());
            out.push(Derived.blockThis() === Derived);
            out.push(Derived.blockField);

            // Arrow in a base-class constructor and derived multi-level class.
            class Mid extends Base {
                constructor() {
                    const pre = () => this.base;
                    super();
                    this.pre = pre;
                }
            }
            class Leaf extends Mid {
                constructor() {
                    const pre = () => this.base;
                    super();
                    this.preLeaf = pre;
                }
            }
            const leaf = new Leaf();
            out.push(leaf.pre());
            out.push(leaf.preLeaf());
            out.push(leaf instanceof Leaf && leaf instanceof Mid && leaf instanceof Base);

            class DerivedField extends Base {
                self = () => this;
            }
            const df = new DerivedField();
            out.push(df.self() === df);

            // Object literal method and getter with escaped arrows.
            const lit = {
                v: "lit",
                m() { return () => this.v; },
                get g() { return () => this.v; },
            };
            out.push(lit.m()());
            out.push(lit.g());

            out.join("|");
            "#,
        );
        assert_eq!(
            out, "nested|11|11|11|11|5|6|B|5|21|9|true|9|B|B|true|true|lit|lit",
            "stress_gc={stress_gc}"
        );
    }
}

#[test]
fn lexical_new_target_escaped_nested_and_class_fields() {
    for stress_gc in [false, true] {
        let mut rt = make_rt(stress_gc);
        let realm = rt.default_realm();
        let out = eval_string(
            &mut rt,
            realm,
            r#"
            function Ctor() {
                this.nt = () => new.target;
                this.nested = () => () => new.target;
                this.own = new.target;
            }
            const normal = Ctor();
            const normalNT = normal === undefined;
            const inst = new Ctor();
            const escaped = inst.nt;
            const escapedNested = inst.nested;

            function outerNT() {
                const make = () => () => new.target;
                return make;
            }
            const inner = outerNT.call({});
            const innerNT = inner()();

            // Normal function's own new.target.
            function Plain() { return new.target; }
            const plainCall = Plain() === undefined;
            const plainNew = new Plain() === Plain;

            // Class fields and static blocks: new.target is undefined, and
            // arrows created there capture that undefined.
            class F {
                direct = new.target;
                arrow = () => new.target;
                nested = () => () => new.target;
                static sdirect = new.target;
                static sarrow = () => new.target;
                static {
                    this.block = new.target;
                    this.blockArrow = () => new.target;
                }
            }
            const f = new F();

            [
                normalNT,
                inst.own === Ctor,
                escaped() === Ctor,
                escapedNested()() === Ctor,
                innerNT === undefined,
                plainCall,
                plainNew,
                f.direct === undefined,
                f.arrow() === undefined,
                f.nested()() === undefined,
                F.sdirect === undefined,
                F.sarrow() === undefined,
                F.block === undefined,
                F.blockArrow() === undefined,
            ].join("|");
            "#,
        );
        assert_eq!(
            out, "true|true|true|true|true|true|true|true|true|true|true|true|true|true",
            "stress_gc={stress_gc}"
        );
    }
}

#[test]
fn lexical_super_methods_getters_setters_static_fields_and_escaped() {
    for stress_gc in [false, true] {
        let mut rt = make_rt(stress_gc);
        let realm = rt.default_realm();
        let out = eval_string(
            &mut rt,
            realm,
            r#"
            class A {
                foo() { return "A.foo:" + this.id; }
                get prop() { return "get:" + this.id; }
                static sfoo() { return "A.sfoo"; }
                static get sprop() { return "A.sprop"; }
            }
            class B extends A {
                constructor(id) {
                    const pre = () => super.foo();
                    super();
                    this.id = id;
                    this.pre = pre;
                    this.ctorSuper = () => super.foo();
                    this.ctorProp = () => super.prop;
                }
                m() { return () => () => super.foo(); }
                get g() { return () => super.prop; }
                set s(v) { this.setter = () => super.prop + ":" + v; }
                fieldArrow = () => super.foo();
                fieldProp = () => super.prop;
                static sm() { return () => super.sfoo(); }
                static sg = () => super.sprop;
                static { this.sb = () => super.sfoo(); this.sbg = () => super.sprop; }
            }
            const b = new B("B1");
            const setterObj = () => {
                b.s = 7;
                return b.setter();
            };
            const pre = b.pre;

            // super() called from an arrow inside a derived constructor.
            class CtorSuper extends A {
                constructor() {
                    const callSuper = () => super();
                    callSuper();
                    this.id = "CS";
                    this.after = () => super.foo();
                }
            }
            const cs = new CtorSuper();

            // super() after the derived constructor's this binding is
            // initialized must still run the super constructor, then throw.
            let superCalls = 0;
            class CountingBase extends A {
                constructor() { super(); superCalls++; }
            }
            class PostSuper extends CountingBase {
                constructor() {
                    super();
                    this.afterCtor = () => super();
                }
            }
            const ps = new PostSuper();
            let postSuperError = "";
            try { ps.afterCtor(); } catch (e) { postSuperError = e.name; }

            class DoubleSuper extends A {
                constructor() {
                    super();
                    this.doubleError = "";
                    try { super(); } catch (e) { this.doubleError = e.name; }
                }
            }
            const ds = new DoubleSuper();
            [
                pre(),
                b.ctorSuper(),
                b.ctorProp(),
                b.m()()(),
                b.g(),
                b.fieldArrow(),
                b.fieldProp(),
                B.sm()(),
                B.sg(),
                B.sb(),
                B.sbg(),
                setterObj(),
                cs.after(),
                postSuperError,
                superCalls,
                ds.doubleError,
            ].join("|");
            "#,
        );
        assert_eq!(
            out,
            "A.foo:B1|A.foo:B1|get:B1|A.foo:B1|get:B1|A.foo:B1|get:B1|A.sfoo|A.sprop|A.sfoo|A.sprop|get:B1:7|A.foo:CS|ReferenceError|2|ReferenceError",
            "stress_gc={stress_gc}"
        );
    }
}

#[test]
fn arrows_in_async_and_generator_frames() {
    for stress_gc in [false, true] {
        let mut rt = make_rt(stress_gc);
        let realm = rt.default_realm();
        eval_value(
            &mut rt,
            realm,
            r#"
            globalThis.__out = [];
            class A { constructor(x) { this.x = x; } foo() { return "A:" + this.x; } }
            class D extends A {
                constructor() {
                    const preThis = () => this;
                    const preSuper = () => super.foo();
                    super(4);
                    this.preThis = preThis;
                    this.preSuper = preSuper;
                    this.asyncArrow = async () => {
                        await 0;
                        return [this.x, new.target === D, super.foo()].join(",");
                    };
                }
            }
            const d = new D();

            async function runAsync() {
                __out.push(d.preThis() === d);
                __out.push(d.preSuper());
                __out.push(await d.asyncArrow());

                const obj = {
                    v: "async",
                    m() {
                        return (async () => { await 0; return this.v; })();
                    },
                };
                __out.push(await obj.m());

                function K() {
                    this.f = async () => { await 0; return new.target; };
                }
                const k = new K();
                __out.push((await k.f()) === K);

                function* gen() {
                    yield 1;
                    const f = () => this.v;
                    const nt = () => new.target;
                    yield [f, nt];
                    return () => this.v;
                }
                const g = gen.call({ v: "gen" });
                g.next();
                const pair = g.next().value;
                __out.push(pair[0]());
                __out.push(pair[1]() === undefined);
                __out.push(g.next().value());
            }
            runAsync().then(() => __out.push("done"), (e) => __out.push("ERR:" + e));
            "#,
        );
        rt.drain_microtasks(realm)
            .unwrap_or_else(|e| panic!("drain failed: {}", rt.format_error(&e)));
        let out = eval_string(&mut rt, realm, "globalThis.__out.join('|')");
        assert_eq!(
            out, "true|A:4|4,true,A:4|async|true|gen|true|gen|done",
            "stress_gc={stress_gc}"
        );
    }
}

#[test]
fn arrow_lexical_captures_survive_stress_gc_cycles() {
    let mut rt = make_rt(true);
    let realm = rt.default_realm();
    let out = eval_string(
        &mut rt,
        realm,
        r#"
        function make() {
            return () => {
                let acc = 0;
                for (let i = 0; i < 50; i++) {
                    const tmp = { i };
                    acc += tmp.i;
                }
                return this.v + acc;
            };
        }
        const f = make.call({ v: 1000 });
        class B { constructor() { this.v = 7; } foo() { return "foo"; } }
        class D extends B {
            constructor() {
                const before = () => this.v;
                super();
                this.before = before;
                this.after = () => () => super.foo();
            }
        }
        let result = f();
        for (let i = 0; i < 40; i++) {
            const d = new D();
            if (d.before() !== 7 || d.after()() !== "foo") {
                result = -1;
            }
            const x = new Array(20).fill({ i });
            if (x[19].i !== i) result = -2;
        }
        result + "|" + f();
        "#,
    );
    assert_eq!(out, "2225|2225");
}

#[test]
fn derived_constructor_this_tdz_before_super() {
    for stress_gc in [false, true] {
        let mut rt = make_rt(stress_gc);
        let realm = rt.default_realm();
        let out = eval_string(
            &mut rt,
            realm,
            r#"
            const out = [];

            // Issue repro: arrow created before super(), called before and after.
            class B {}
            class D extends B {
                constructor() {
                    const f = () => this;
                    let before = "";
                    try { f(); before = "no"; } catch (e) { before = e.name; }
                    out.push(before);
                    super();
                    out.push(f() instanceof D);
                }
            }
            const d = new D();
            out.push(d instanceof D);

            // Direct this / this.x / super.prop before super.
            class A { foo() { return 1; } get g() { return 2; } }
            class C extends A {
                constructor() {
                    const nested = () => () => this;
                    for (const fn of [
                        () => this,
                        () => this.x,
                        () => super.foo,
                        () => super.g,
                        () => nested()(),
                    ]) {
                        try { fn(); out.push("no"); }
                        catch (e) { out.push(e.name); }
                    }
                    super();
                    this.x = 7;
                    out.push(this instanceof C);
                    out.push(this.x);
                    out.push(super.foo === A.prototype.foo);
                    out.push(super.g);
                    out.push(nested()() === this);
                }
            }
            const c = new C();
            out.push(c instanceof C);

            // Arrow super() before constructor super() initializes this.
            class E extends A {
                constructor() {
                    const callSuper = () => super();
                    callSuper();
                    this.after = () => super.foo();
                    out.push(this instanceof E);
                    out.push(this.after());
                }
            }
            const e = new E();
            out.push(e instanceof E);

            // Returning an object before super is allowed; primitive/undefined
            // returns are TypeError/ReferenceError per spec.
            class ObjRet extends A {
                constructor() { return { ok: 1 }; }
            }
            const objRet = new ObjRet();
            out.push(objRet.ok);
            out.push(objRet instanceof ObjRet);

            class PrimRet extends A {
                constructor() { return 42; }
            }
            try { new PrimRet(); out.push("no"); }
            catch (e) { out.push(e.name); }

            class UndefRet extends A {
                constructor() { }
            }
            try { new UndefRet(); out.push("no"); }
            catch (e) { out.push(e.name); }

            class AfterSuperPrimRet extends A {
                constructor() { super(); return 42; }
            }
            try { new AfterSuperPrimRet(); out.push("no"); }
            catch (e) { out.push(e.name); }

            // Multi-level derived chain still constructs with TDZ per level.
            class Base { constructor() { this.base = 1; } }
            class Mid extends Base {
                constructor() {
                    const pre = () => this;
                    try { pre(); out.push("no"); } catch (e) { out.push(e.name); }
                    super();
                    this.pre = pre;
                }
            }
            class Leaf extends Mid {
                constructor() {
                    const pre = () => this;
                    try { pre(); out.push("no"); } catch (e) { out.push(e.name); }
                    super();
                    this.preLeaf = pre;
                }
            }
            const leaf = new Leaf();
            out.push(leaf.pre() === leaf);
            out.push(leaf.preLeaf() === leaf);
            out.push(leaf.base);

            out.join("|");
            "#,
        );
        assert_eq!(
            out,
            "ReferenceError|true|true|ReferenceError|ReferenceError|ReferenceError|ReferenceError|ReferenceError|true|7|true|2|true|true|true|1|true|1|false|TypeError|ReferenceError|TypeError|ReferenceError|ReferenceError|true|true|1",
            "stress_gc={stress_gc}"
        );
    }
}

#[test]
fn class_field_new_target_is_valid_syntax() {
    let mut rt = make_rt(false);
    let realm = rt.default_realm();
    let out = eval_string(
        &mut rt,
        realm,
        "class C { x = new.target; y = () => new.target; static { this.z = new.target; } } new C().y() === undefined",
    );
    assert_eq!(out, "true");
}
