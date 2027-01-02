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
fn issue13_exact_repros_and_primitive_computed_access() {
    for stress_gc in [false, true] {
        let mut rt = make_rt(stress_gc);
        let realm = rt.default_realm();
        let out = eval_string(
            &mut rt,
            realm,
            r#"
            const err = (fn) => { try { fn(); return "no"; } catch (e) { return e.name; } };
            const show = (v) => v === undefined ? "undefined" : String(v);
            const out = [];

            // Exact issue #13 repro lines.
            out.push(typeof (133)["toString"]);
            out.push(typeof (1.5)["toFixed"]);
            out.push(typeof true["valueOf"]);
            out.push(Symbol("hi")["description"]);
            out.push(typeof (42n)["toString"]);
            out.push("abc"["length"]);
            out.push("abc"["0"]);

            // Number primitives.
            out.push((133)["toString"]());
            out.push((1.5)["toFixed"](1));
            out.push((1.2345)["toPrecision"](3));
            out.push((255)["toString"](16));
            out.push((123.456)["toString"]());
            out.push((7)["toFixed"](2));
            out.push((NaN)["toString"]());
            out.push((Infinity)["toString"]());
            out.push((-Infinity)["toString"]());
            out.push((-0)["toString"]());
            out.push((7)["valueOf"]() === 7);

            // Boolean primitives.
            out.push(true["toString"]());
            out.push(false["toString"]());
            out.push(true["valueOf"]());
            out.push(false["valueOf"]() === false);

            // Symbol primitives.
            const sym = Symbol("hi");
            out.push(sym["toString"]());
            out.push(sym["valueOf"]() === sym);
            out.push(show(Symbol()["description"]));
            out.push(Symbol("")["description"]);
            out.push(sym["constructor"] === Symbol);
            out.push(sym[Symbol.toStringTag]);
            out.push(sym[Symbol.toPrimitive]("string") === sym);
            out.push(Symbol.for("issue13")["description"]);

            // BigInt primitives.
            out.push((42n)["toString"]());
            out.push((42n)["toString"](16));
            out.push((42n)["valueOf"]() === 42n);
            out.push((0n)["toString"]());
            out.push((123456789012345678901234567890n)["toString"]());

            // String primitives: length, indices, out-of-range, prototype methods.
            out.push("abc"["length"]);
            out.push("abc"[0]);
            out.push("abc"[2]);
            out.push(show("abc"[3]));
            out.push(show("abc"[-1]));
            out.push("abc"[1.0]);
            out.push("abc"["1"]);
            out.push(show("abc"[1.5]));
            out.push(show("abc"[NaN]));
            out.push(""["length"]);
            out.push(show(""[0]));
            out.push("abc"["charAt"](1));
            out.push("abc"["toUpperCase"]());
            out.push("abc"["slice"](1));
            out.push("abc"["concat"]("def"));
            out.push("abc"["constructor"] === String);
            out.push("abc"["toString"]());
            out.push("abc"["valueOf"]());
            out.push(show("abc"[null]));
            out.push(show("abc"[undefined]));
            out.push(show("abc"[true]));

            // Key coercion via object and variable keys.
            const zeroKey = { toString() { return "0"; } };
            const nk = 1;
            out.push("abc"[zeroKey]);
            out.push("abc"[nk]);
            out.push((133)[{ toString() { return "toString"; } }]());

            // Computed Symbol keys on primitives and prototypes.
            out.push(typeof "abc"[Symbol.iterator]);
            out.push("abc"[Symbol.iterator]().next().value);
            const strSym = Symbol("strSym");
            String.prototype[strSym] = function () {
                "use strict";
                return typeof this + ":" + this;
            };
            out.push("xyz"[strSym]());
            const numSym = Symbol("numSym");
            Number.prototype[numSym] = function () {
                "use strict";
                return typeof this + ":" + this;
            };
            out.push((5)[numSym]());

            // Surrogate pairs and lone surrogates.
            const HI = "\uD83D";
            const LO = "\uDE00";
            const PAIR = "\uD83D\uDE00";
            out.push(PAIR["length"]);
            out.push(PAIR[0].charCodeAt(0));
            out.push(PAIR[1].charCodeAt(0));
            out.push(PAIR[0] === HI);
            out.push(PAIR[1] === LO);
            out.push(show(PAIR[2]));
            out.push(PAIR["0"].charCodeAt(0));
            out.push(PAIR["1"].charCodeAt(0));
            out.push(show(PAIR[HI]));
            out.push(HI["length"]);
            out.push(HI[0].charCodeAt(0));
            out.push(LO["length"]);
            out.push(LO[0].charCodeAt(0));
            const mixed = "a" + HI + "b";
            out.push(mixed["length"]);
            out.push(mixed[1].charCodeAt(0));
            out.push(mixed[1] === HI);
            out.push(mixed[2]);
            out.push(("a" + LO)["1"].charCodeAt(0));

            // Parity with dot access.
            out.push(
                (133)["toString"] === (133).toString &&
                (1.5)["toFixed"] === (1.5).toFixed &&
                true["valueOf"] === true.valueOf &&
                sym["description"] === sym.description &&
                sym["toString"] === sym.toString &&
                (42n)["toString"] === (42n).toString &&
                "abc"["length"] === "abc".length &&
                "abc"["charAt"] === "abc".charAt &&
                "abc"[0] === "abc"["0"] &&
                "abc"[0] === "abc"["\x30"]
            );

            // null / undefined computed access still throws TypeError after
            // evaluating the key expression.
            out.push(err(() => null["x"]));
            out.push(err(() => undefined[0]));
            out.push(err(() => null["length"]));
            out.push(err(() => undefined[Symbol.iterator]));
            out.push(err(() => null[0]));
            let touched = 0;
            out.push(err(() => null[(touched++, "x")]));
            out.push(touched);

            out.join("|");
            "#,
        );
        assert_eq!(
            out,
            "function|function|function|hi|function|3|a|\
             133|1.5|1.23|ff|123.456|7.00|NaN|Infinity|-Infinity|0|true|\
             true|false|true|true|\
             Symbol(hi)|true|undefined||true|Symbol|true|issue13|\
             42|2a|true|0|123456789012345678901234567890|\
             3|a|c|undefined|undefined|b|b|undefined|undefined|0|undefined|\
             b|ABC|bc|abcdef|true|abc|abc|undefined|undefined|undefined|\
             a|b|133|\
             function|a|string:xyz|number:5|\
             2|55357|56832|true|true|undefined|55357|56832|undefined|\
             1|55357|1|56832|\
             3|55357|true|b|56832|\
             true|\
             TypeError|TypeError|TypeError|TypeError|TypeError|TypeError|1",
            "stress_gc={stress_gc}"
        );
    }
}

#[test]
fn computed_getters_receivers_and_prototype_parity() {
    for stress_gc in [false, true] {
        let mut rt = make_rt(stress_gc);
        let realm = rt.default_realm();
        let out = eval_string(
            &mut rt,
            realm,
            r#"
            const out = [];
            const sym = Symbol("hi");

            Object.defineProperty(Number.prototype, "issue13NumGetter", {
                configurable: true,
                get: function () { "use strict"; return typeof this + ":" + this; }
            });
            Object.defineProperty(Boolean.prototype, "issue13BoolGetter", {
                configurable: true,
                get: function () { "use strict"; return typeof this + ":" + this; }
            });
            Object.defineProperty(String.prototype, "issue13StrGetter", {
                configurable: true,
                get: function () { "use strict"; return typeof this + ":" + this + ":" + this["length"]; }
            });
            Object.defineProperty(BigInt.prototype, "issue13BiGetter", {
                configurable: true,
                get: function () { "use strict"; return typeof this + ":" + this; }
            });
            Object.defineProperty(Symbol.prototype, "issue13SymGetter", {
                configurable: true,
                get: function () { "use strict"; return typeof this + ":" + (this === sym); }
            });
            Object.defineProperty(Object.prototype, "issue13ObjGetter", {
                configurable: true,
                get: function () { "use strict"; return typeof this; }
            });
            Object.defineProperty(String.prototype, "issue13Last", {
                configurable: true,
                get: function () { "use strict"; return this[this["length"] - 1]; }
            });

            Number.prototype.issue13NumMethod = function (arg) {
                "use strict";
                return typeof this + ":" + this + ":" + arg;
            };
            Boolean.prototype.issue13BoolMethod = function () {
                "use strict";
                return typeof this + ":" + this;
            };
            String.prototype.issue13StrMethod = function () {
                "use strict";
                return typeof this + ":" + this;
            };
            BigInt.prototype.issue13BiMethod = function () {
                "use strict";
                return typeof this + ":" + this;
            };
            Symbol.prototype.issue13SymMethod = function () {
                "use strict";
                return typeof this + ":" + (this === sym);
            };

            const customSym = Symbol("custom");
            Object.defineProperty(Number.prototype, customSym, {
                configurable: true,
                get: function () { "use strict"; return typeof this + ":" + this; }
            });

            // Prototype getters and methods through computed access.
            out.push((7)["issue13NumGetter"]);
            out.push((7)["issue13NumMethod"](3));
            out.push(true["issue13BoolGetter"]);
            out.push(true["issue13BoolMethod"]());
            out.push("abc"["issue13StrGetter"]);
            out.push("abc"["issue13StrMethod"]());
            out.push((42n)["issue13BiGetter"]);
            out.push((42n)["issue13BiMethod"]());
            out.push(sym["issue13SymGetter"]);
            out.push(sym["issue13SymMethod"]());

            // Object.prototype accessors on primitive receivers.
            out.push((1)["issue13ObjGetter"]);
            out.push(true["issue13ObjGetter"]);
            out.push("x"["issue13ObjGetter"]);
            out.push(sym["issue13ObjGetter"]);
            out.push((1n)["issue13ObjGetter"]);

            // Computed keys via object coercion and Symbols.
            const getterKey = { toString: function () { return "issue13NumGetter"; } };
            out.push((9)[getterKey]);
            out.push((11)[customSym]);

            // Getters using computed string indexing internally, including
            // surrogate code units.
            out.push("xyz"["issue13Last"]);
            out.push(("a\uD83D\uDE00")["issue13Last"].charCodeAt(0));

            // Boxed wrappers keep object receiver semantics and own string
            // indices/length.
            out.push((new Number(5))["issue13NumGetter"]);
            const so = new String("abc");
            out.push(so["length"]);
            out.push(so[0]);
            out.push(so["issue13StrGetter"]);

            // Objects, arrays, functions and Proxy traps are unchanged.
            let trapKeys = [];
            const target = { a: 10 };
            const proxy = new Proxy(target, {
                get(t, k, r) {
                    trapKeys.push(typeof k === "symbol" ? "sym" : k);
                    return Reflect.get(t, k, r);
                }
            });
            out.push(proxy["a"]);
            out.push(proxy["a"]);
            out.push(trapKeys.join(","));
            out.push([1, 2, 3]["length"]);
            out.push([1, 2, 3][1]);
            out.push(({ x: 5 })["x"]);
            out.push((function named() {})["name"]);

            out.join("|");
            "#,
        );
        assert_eq!(
            out,
            "number:7|number:7:3|boolean:true|boolean:true|string:abc:3|string:abc|\
             bigint:42|bigint:42|symbol:true|symbol:true|\
             number|boolean|string|symbol|bigint|\
             number:9|number:11|\
             z|56832|\
             object:5|3|a|object:abc:3|\
             10|10|a,a|3|2|5|named",
            "stress_gc={stress_gc}"
        );
    }
}

#[test]
fn computed_access_stress_gc() {
    for stress_gc in [false, true] {
        let mut rt = make_rt(stress_gc);
        let realm = rt.default_realm();
        let out = eval_string(
            &mut rt,
            realm,
            r#"
            const HI = "\uD83D";
            const LO = "\uDE00";
            let ok = true;
            let count = 0;
            for (let i = 0; i < 300; i++) {
                const s = "s" + i + HI + LO;
                if (s["length"] !== 3 + String(i).length) ok = false;
                if (s["0"] !== "s") ok = false;
                if (s[s["length"] - 2] !== HI) ok = false;
                if (s[s["length"] - 1] !== LO) ok = false;
                if (s[0].charCodeAt(0) !== 115) ok = false;
                if ((i)["toString"]() !== String(i)) ok = false;
                if (i["toFixed"](0) !== String(i)) ok = false;
                if ((i % 2 === 0)["valueOf"]() !== (i % 2 === 0)) ok = false;
                if (true["toString"]() !== "true") ok = false;
                const bi = BigInt(i);
                if (bi["toString"]() !== String(i)) ok = false;
                const sy = Symbol("d" + i);
                if (sy["description"] !== "d" + i) ok = false;
                if (sy["toString"]() !== "Symbol(d" + i + ")") ok = false;
                count += s["length"];
            }
            ok + ":" + count;
            "#,
        );
        rt.collect_garbage();
        assert_eq!(out, "true:1690", "stress_gc={stress_gc}");
    }
}
