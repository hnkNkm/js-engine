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
fn function_kinds_prototype_and_constructability_matrix() {
    for stress_gc in [false, true] {
        let mut rt = make_rt(stress_gc);
        let realm = rt.default_realm();
        let out = eval_string(
            &mut rt,
            realm,
            r#"
            function f() {}
            const g = function () {};
            const arrow = () => {};
            const asyncArrow = async () => {};
            const obj = { m() {}, get x() { return 1; }, set x(v) {}, *gm() {}, async am() {} };
            class C { constructor() {} m() {} static sm() {} get p() { return 1; } }
            class D extends C {}
            async function af() {}
            function* gen() {}
            async function* agen() {}

            const throwsType = (fn) => { try { fn(); return false; } catch (e) { return e instanceof TypeError; } };
            const row = (name, fn) => {
                const d = Object.getOwnPropertyDescriptor(fn, "prototype");
                let newOk = true;
                try { new fn(); } catch (e) { newOk = !(e instanceof TypeError); }
                let rcOk = true;
                try { Reflect.construct(fn, []); } catch (e) { rcOk = !(e instanceof TypeError); }
                let inst = "none";
                try { inst = String(({}) instanceof fn); } catch (e) { inst = e instanceof TypeError ? "throw" : "other"; }
                return [
                    name,
                    fn.hasOwnProperty("prototype"),
                    "prototype" in fn,
                    d === undefined ? "undef" : [d.writable, d.enumerable, d.configurable].join(":"),
                    newOk,
                    rcOk,
                    inst,
                    Object.getOwnPropertyNames(fn).join(","),
                ].join("/");
            };
            const rows = [
                row("f", f),
                row("g", g),
                row("arrow", arrow),
                row("asyncArrow", asyncArrow),
                row("m", obj.m),
                row("get", Object.getOwnPropertyDescriptor(obj, "x").get),
                row("set", Object.getOwnPropertyDescriptor(obj, "x").set),
                row("gm", obj.gm),
                row("am", obj.am),
                row("C", C),
                row("D", D),
                row("C.m", C.prototype.m),
                row("C.sm", C.sm),
                row("af", af),
                row("gen", gen),
                row("agen", agen),
            ];
            const ctorBackrefs = [
                f.prototype.constructor === f,
                g.prototype.constructor === g,
                C.prototype.constructor === C,
                D.prototype.constructor === D,
                Object.getOwnPropertyDescriptor(f.prototype, "constructor").writable,
                Object.getOwnPropertyDescriptor(f.prototype, "constructor").enumerable,
                Object.getOwnPropertyDescriptor(f.prototype, "constructor").configurable,
            ].join(":");
            const genChain = [
                Object.getPrototypeOf(gen.prototype) === Object.getPrototypeOf(gen()),
                Object.getPrototypeOf(agen.prototype) === Object.getPrototypeOf(agen()),
                Object.getPrototypeOf(gen.prototype) !== Object.prototype,
                Object.getPrototypeOf(agen.prototype) !== Object.prototype,
            ].join(":");
            rows.join("|") + "||" + ctorBackrefs + "||" + genChain;
            "#,
        );
        let expected_rows = [
            "f/true/true/true:false:false/true/true/false/length,name,prototype",
            "g/true/true/true:false:false/true/true/false/length,name,prototype",
            "arrow/false/false/undef/false/false/throw/length,name",
            "asyncArrow/false/false/undef/false/false/throw/length,name",
            "m/false/false/undef/false/false/throw/length,name",
            "get/false/false/undef/false/false/throw/length,name",
            "set/false/false/undef/false/false/throw/length,name",
            "gm/false/false/undef/false/false/throw/length,name",
            "am/false/false/undef/false/false/throw/length,name",
            "C/true/true/false:false:false/true/true/false/length,name,prototype,sm",
            "D/true/true/false:false:false/true/true/false/length,name,prototype",
            "C.m/false/false/undef/false/false/throw/length,name",
            "C.sm/false/false/undef/false/false/throw/length,name",
            "af/false/false/undef/false/false/throw/length,name",
            "gen/true/true/true:false:false/false/false/false/length,name,prototype",
            "agen/true/true/true:false:false/false/false/false/length,name,prototype",
        ]
        .join("|");
        let expected =
            format!("{expected_rows}||true:true:true:true:true:false:true||true:true:true:true");
        assert_eq!(out, expected, "stress_gc={stress_gc}");
    }
}

#[test]
fn function_prototype_define_delete_and_bind_semantics() {
    let mut rt = make_rt(false);
    let realm = rt.default_realm();
    let out = eval_string(
        &mut rt,
        realm,
        r#"
        const out = [];
        const throwsType = (fn) => { try { fn(); return false; } catch (e) { return e instanceof TypeError; } };

        function Point(x, y) { this.x = x; this.y = y; }
        const BoundPoint = Point.bind(null, 10);
        const p = new BoundPoint(32);
        out.push("bound=" + [
            BoundPoint.hasOwnProperty("prototype"),
            "prototype" in BoundPoint,
            Object.getOwnPropertyDescriptor(BoundPoint, "prototype") === undefined,
            p.x,
            p.y,
            p instanceof Point,
            p instanceof BoundPoint,
            Point.length,
            BoundPoint.length,
            Point.bind(null, 1, 2, 3).length,
            BoundPoint.name,
        ].join(":"));

        const arrow = () => {};
        const boundArrow = arrow.bind(null);
        const method = ({ m() {} }).m;
        const boundMethod = method.bind(null);
        out.push("boundNonCtor=" + [
            throwsType(() => new boundArrow()),
            throwsType(() => Reflect.construct(boundArrow, [])),
            throwsType(() => new boundMethod()),
            throwsType(() => Reflect.construct(boundMethod, [])),
            throwsType(() => ({} instanceof boundArrow)),
            boundArrow.hasOwnProperty("prototype"),
            boundMethod.hasOwnProperty("prototype"),
        ].join(":"));

        class C { constructor() {} m() {} static sm() {} }
        let strictThrow = false;
        try { (function () { "use strict"; C.prototype = {}; })(); } catch (e) { strictThrow = e instanceof TypeError; }
        out.push("classProto=" + [
            Object.getOwnPropertyDescriptor(C, "prototype").writable,
            Object.getOwnPropertyDescriptor(C, "prototype").enumerable,
            Object.getOwnPropertyDescriptor(C, "prototype").configurable,
            strictThrow,
            Reflect.defineProperty(C, "prototype", { value: {} }),
            Reflect.defineProperty(C, "prototype", { writable: true }),
        ].join(":"));

        function F() {}
        out.push("fnProtoRO=" + [
            Reflect.defineProperty(F, "prototype", { writable: false }),
            Object.getOwnPropertyDescriptor(F, "prototype").writable,
            Reflect.defineProperty(F, "prototype", { writable: true }),
            throwsType(() => (function () { "use strict"; F.prototype = {}; })()),
        ].join(":"));

        const m = ({ m() {} }).m;
        out.push("methodAddProto=" + [
            Reflect.defineProperty(m, "prototype", { value: 7, writable: true, enumerable: false, configurable: true }),
            m.prototype,
            m.hasOwnProperty("prototype"),
            delete m.prototype,
            m.hasOwnProperty("prototype"),
            throwsType(() => new m()),
        ].join(":"));

        const d = Object.getOwnPropertyDescriptor(({ m() {} }).m, "prototype");
        out.push("methodDesc=" + (d === undefined));
        out.join("|");
        "#,
    );
    assert_eq!(
        out,
        [
            "bound=false:false:true:10:32:true:true:2:1:0:bound Point",
            "boundNonCtor=true:true:true:true:true:false:false",
            "classProto=false:false:false:true:false:false",
            "fnProtoRO=true:false:false:true",
            "methodAddProto=true:7:true:true:false:true",
            "methodDesc=true",
        ]
        .join("|")
    );
}

#[test]
fn function_metadata_and_instanceof_survive_stress_gc() {
    for stress_gc in [false, true] {
        let mut rt = make_rt(stress_gc);
        let realm = rt.default_realm();
        let out = eval_string(
            &mut rt,
            realm,
            r#"
            for (let i = 0; i < 80; i++) {
                function F() {}
                const arrow = () => {};
                class C { m() {} }
                const gen = function* () {};
                const af = async function () {};
                const bf = F.bind(null);
                const ba = arrow.bind(null);
                if (!Object.prototype.hasOwnProperty.call(F, "prototype")
                    || Object.prototype.hasOwnProperty.call(arrow, "prototype")
                    || Object.prototype.hasOwnProperty.call(C.prototype.m, "prototype")
                    || !Object.prototype.hasOwnProperty.call(gen, "prototype")
                    || Object.prototype.hasOwnProperty.call(af, "prototype")
                    || Object.prototype.hasOwnProperty.call(bf, "prototype")) {
                    throw new Error("metadata:" + i);
                }
                let threw = false;
                try { new arrow(); } catch (e) { threw = e instanceof TypeError; }
                if (!threw || !(new F() instanceof F) || !(new C() instanceof C)) {
                    throw new Error("construct:" + i);
                }
                let threwArrowInst = false;
                try { ({}) instanceof arrow; } catch (e) { threwArrowInst = e instanceof TypeError; }
                let threwBAInst = false;
                try { ({}) instanceof ba; } catch (e) { threwBAInst = e instanceof TypeError; }
                if (!threwArrowInst || !threwBAInst || (new bf() instanceof F) !== true) {
                    throw new Error("instanceof:" + i);
                }
            }
            "OK";
            "#,
        );
        assert_eq!(out, "OK", "stress_gc={stress_gc}");
    }
}
