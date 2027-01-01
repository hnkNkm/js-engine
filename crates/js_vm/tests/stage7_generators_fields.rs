use js_vm::{HostHooks, Runtime};

struct TestHooks {
    logs: Vec<String>,
    modules: Vec<(String, String)>,
}

impl TestHooks {
    fn new(modules: Vec<(&str, &str)>) -> Self {
        Self {
            logs: Vec::new(),
            modules: modules
                .into_iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
        }
    }
}

impl HostHooks for TestHooks {
    fn console_log(&mut self, line: &str) {
        self.logs.push(line.to_string());
    }

    fn now_millis(&self) -> f64 {
        0.0
    }

    fn load_module(
        &mut self,
        _referrer: &str,
        specifier: &str,
    ) -> Result<(String, String), String> {
        for (k, v) in &self.modules {
            if k == specifier {
                return Ok((k.clone(), v.clone()));
            }
        }
        Err(format!("module not found: {specifier}"))
    }
}

fn eval(src: &str, stress_gc: bool) -> String {
    let mut rt = Runtime::new(Box::new(TestHooks::new(vec![])));
    rt.set_stress_gc(stress_gc);
    let realm = rt.default_realm();
    let val = rt.eval_script(realm, src, false).expect("eval failed");
    rt.drain_microtasks(realm).expect("microtasks failed");
    rt.format_value(val)
}

#[test]
fn generators_yield_two_way_return_throw_and_delegate() {
    let src = r#"
        function* counter(start) {
            const a = yield start;
            const b = yield a + 10;
            return b * 2;
        }
        const g = counter(5);
        const r1 = g.next(999); // ignored on SuspendedStart
        const r2 = g.next(7);
        const r3 = g.next(21);
        const r4 = g.next(100);

        const tag = Object.prototype.toString.call(counter(0));

        function* inner() {
            yield "a";
            yield "b";
            return "END";
        }
        function* outer() {
            const ret = yield* inner();
            yield ret;
        }
        const delegated = [...outer()].join(",");

        function* withThrow() {
            try {
                yield 1;
                yield 2;
            } catch (e) {
                yield "caught:" + e;
            }
        }
        const gt = withThrow();
        const t1 = gt.next().value;
        const t2 = gt.throw("boom").value;
        const t3 = gt.next().done;

        function* withReturn() {
            yield 10;
            yield 20;
        }
        const gr = withReturn();
        const gr1 = gr.next().value;
        const gr2 = gr.return(99);
        const gr3 = gr.next();

        const obj = {
            *seq() {
                yield 1;
                yield 2;
                yield 3;
            }
        };
        let sum = 0;
        for (const x of obj.seq()) sum += x;

        class GenHost {
            *items() {
                yield "x";
                yield "y";
            }
        }
        const clsGen = [...new GenHost().items()].join("");

        [
            r1.value, r1.done,
            r2.value, r2.done,
            r3.value, r3.done,
            r4.value, r4.done,
            tag,
            delegated,
            t1, t2, t3,
            gr1, gr2.value, gr2.done, gr3.done,
            sum,
            clsGen,
        ].join("|");
    "#;
    let expected = "5|false|17|false|42|true||true|[object Generator]|a,b,END|1|caught:boom|true|10|99|true|true|6|xy";
    assert_eq!(eval(src, false), expected);
    assert_eq!(eval(src, true), expected);
}

#[test]
fn logical_assignment_short_circuits_without_writes() {
    let src = r#"
        let a = 0;
        a &&= 10;
        let b = 1;
        b &&= 20;

        let c = 0;
        c ||= 30;
        let d = 5;
        d ||= 40;

        let e = null;
        e ??= 50;
        let f = 0;
        f ??= 60;
        let g = false;
        g ??= 70;
        let h = undefined;
        h ??= 80;

        // Closure upvalue
        function makeCounter() {
            let v = null;
            return {
                get: () => v,
                init: (x) => (v ??= x),
            };
        }
        const ctr = makeCounter();
        const uv1 = ctr.init(42);
        const uv2 = ctr.init(99);

        // Setter must NOT be called when short-circuited
        let setCalls = 0;
        const box = {
            _x: 7,
            get x() { return this._x; },
            set x(v) { setCalls++; this._x = v; },
        };
        box.x ||= 999;
        box.x ??= 888;
        const setsBefore = setCalls;
        box.x &&= 12;
        const setsAfter = setCalls;

        // Computed element
        const arr = [null, 2, false];
        arr[0] ??= 11;
        arr[1] ||= 22;
        arr[2] &&= 33;

        [a, b, c, d, e, f, g, h, uv1, uv2, setsBefore, setsAfter, box.x, arr.join(",")].join("|");
    "#;
    assert_eq!(
        eval(src, false),
        "0|20|30|5|50|0|false|80|42|42|0|1|12|11,2,false"
    );
}

#[test]
fn arguments_object_and_lexical_arrow_capture() {
    let src = r#"
        function sumAll() {
            let s = 0;
            for (let i = 0; i < arguments.length; i++) {
                s += arguments[i];
            }
            return s + ":" + [...arguments].join(",");
        }

        function outer() {
            const exprArrow = () => arguments[0] + arguments[1];
            const blockArrow = () => { return arguments.length; };
            return exprArrow() + ":" + blockArrow();
        }

        function shadowed(arguments) {
            return arguments;
        }

        [sumAll(1, 2, 3, 4), outer(10, 25), shadowed(77)].join("|");
    "#;
    assert_eq!(eval(src, false), "10:1,2,3,4|35:2|77");
}

#[test]
fn class_fields_private_members_and_derived_init() {
    let src = r##"
        function makeBase(factor) {
            return class Base {
                baseField = 10 * factor;
                uninit;
                static tag = "BASE";
                ["comp" + 1] = 123;
            };
        }
        const Base = makeBase(2);

        class Derived extends Base {
            #secret = 41;
            pub = 5;
            static count = 0;
            constructor(delta) {
                super();
                this.#secret += delta;
                this.seenInCtor = this.pub + this.baseField;
                Derived.count++;
            }
            #double() {
                return this.#secret * 2;
            }
            reveal() {
                return this.#double();
            }
            hasSecret(other) {
                return #secret in other;
            }
            hasFakeSecret(other) {
                return "#secret" in other;
            }
        }

        class DefaultDerived extends Base {
            extra = 99;
        }

        const d = new Derived(1);
        const dd = new DefaultDerived();
        const plain = { pub: 5 };

        const keys = Object.keys(d).sort().join(",");
        const ownNames = Object.getOwnPropertyNames(d).sort().join(",");
        const reflectKeys = Reflect.ownKeys(d).map(String).sort().join(",");
        let forInKeys = [];
        for (const k in d) forInKeys.push(k);
        forInKeys.sort();
        const assigned = Object.keys(Object.assign({}, d)).sort().join(",");
        const spread = Object.keys({ ...d }).sort().join(",");
        const json = JSON.stringify(d);

        [
            d.baseField,
            d.uninit,
            d.comp1,
            d.pub,
            d.seenInCtor,
            d.reveal(),
            d.hasSecret(d),
            d.hasSecret(plain),
            d.hasFakeSecret(d),
            Base.tag,
            Derived.count,
            dd.baseField,
            dd.extra,
            keys,
            ownNames,
            reflectKeys,
            forInKeys.join(","),
            assigned,
            spread,
            json.includes("secret"),
        ].join("|");
    "##;
    let expected = "20||123|5|25|84|true|false|false|BASE|1|20|99|baseField,comp1,pub,seenInCtor,uninit|baseField,comp1,pub,seenInCtor,uninit|baseField,comp1,pub,seenInCtor,uninit|baseField,comp1,pub,seenInCtor,uninit|baseField,comp1,pub,seenInCtor,uninit|baseField,comp1,pub,seenInCtor,uninit|false";
    assert_eq!(eval(src, false), expected);
    assert_eq!(eval(src, true), expected);
}

#[test]
fn dynamic_import_resolves_and_rejects() {
    let mut rt = Runtime::new(Box::new(TestHooks::new(vec![(
        "./math.js",
        "export const add = (a, b) => a + b; export default 42;",
    )])));
    let realm = rt.default_realm();
    let src = r#"
        let out = "";
        async function run() {
            const ns = await import("./math.js");
            out += ns.add(20, 22) + ":" + ns.default;
            try {
                await import("./missing.js");
                out += ":NOERR";
            } catch (e) {
                out += ":ERR";
            }
        }
        run();
    "#;
    rt.eval_script(realm, src, false).expect("eval failed");
    rt.drain_microtasks(realm).expect("microtasks failed");
    let out = rt.get_global_str(realm, "out");
    assert_eq!(rt.format_value(out), "42:42:ERR");
}
