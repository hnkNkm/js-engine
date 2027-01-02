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
fn number_boolean_constructor_metadata_and_prototypes() {
    for stress_gc in [false, true] {
        let mut rt = make_rt(stress_gc);
        let realm = rt.default_realm();
        let out = eval_string(
            &mut rt,
            realm,
            r#"
            var out = [];
            const num = new Number(2);
            const bool = new Boolean(false);
            out.push(typeof num, num instanceof Number, Object.getPrototypeOf(num) === Number.prototype);
            out.push(num.valueOf(), num.toString(), Object.prototype.toString.call(num));
            out.push(Object.getOwnPropertyNames(num).length, Object.keys(num).length, Reflect.ownKeys(num).length);
            out.push(Object.prototype.hasOwnProperty.call(num, "\0primitive"), num["\0primitive"] === undefined, ("\0primitive" in num));
            out.push(Object.getOwnPropertyDescriptor(num, "\0primitive") === undefined);
            out.push(typeof bool, bool instanceof Boolean, Object.getPrototypeOf(bool) === Boolean.prototype);
            out.push(bool.valueOf(), bool.toString(), Object.prototype.toString.call(bool));
            out.push(Number.length, Number.name, Boolean.length, Boolean.name);
            out.push(Number.prototype.constructor === Number, Boolean.prototype.constructor === Boolean);
            out.push(Object.prototype.toString.call(Number.prototype), Number.prototype.valueOf(), Number.prototype.toString());
            out.push(Object.prototype.toString.call(Boolean.prototype), Boolean.prototype.valueOf(), Boolean.prototype.toString());
            const numProtoDesc = Object.getOwnPropertyDescriptor(Number, "prototype");
            const boolProtoDesc = Object.getOwnPropertyDescriptor(Boolean, "prototype");
            out.push(numProtoDesc.writable, numProtoDesc.enumerable, numProtoDesc.configurable);
            out.push(boolProtoDesc.writable, boolProtoDesc.enumerable, boolProtoDesc.configurable);
            const numCtorDesc = Object.getOwnPropertyDescriptor(Number.prototype, "constructor");
            const boolCtorDesc = Object.getOwnPropertyDescriptor(Boolean.prototype, "constructor");
            out.push(numCtorDesc.writable, numCtorDesc.enumerable, numCtorDesc.configurable);
            out.push(boolCtorDesc.writable, boolCtorDesc.enumerable, boolCtorDesc.configurable);
            out.push(typeof Number(2), typeof Boolean(0), typeof new Number(2), typeof new Boolean(true));
            out.push(Number.prototype.hasOwnProperty("toLocaleString"), Boolean.prototype.hasOwnProperty("toLocaleString"));
            out.join("|");
            "#,
        );
        assert_eq!(
            out,
            "object|true|true|2|2|[object Number]|0|0|0|false|true|false|true|object|true|true|false|false|[object Boolean]|1|Number|1|Boolean|true|true|[object Number]|0|0|[object Boolean]|false|false|false|false|false|false|false|false|true|false|true|true|false|true|number|boolean|object|object|true|false",
            "stress_gc={stress_gc}"
        );
    }
}

#[test]
fn number_boolean_methods_and_receiver_validation() {
    for stress_gc in [false, true] {
        let mut rt = make_rt(stress_gc);
        let realm = rt.default_realm();
        let out = eval_string(
            &mut rt,
            realm,
            r#"
            var out = [];
            const w = new Number(1234.5678);
            out.push(w.valueOf(), w.toString(), w.toLocaleString());
            out.push(w.toFixed(2), w.toExponential(2), w.toPrecision(5));
            out.push(Number.prototype.toString.call(Object(8), 2));
            out.push(Number.prototype.toFixed.call(Object(2), 1));
            out.push(Number.prototype.toLocaleString.call(Object(1234.5)));
            out.push(Boolean.prototype.valueOf.call(new Boolean(false)));
            out.push(Boolean.prototype.toString.call(Object(true)));
            out.push(new Boolean(false).toLocaleString());
            const err = (fn) => {
                try {
                    fn();
                    return "no";
                } catch (e) {
                    return e.name;
                }
            };
            out.push(err(() => Number.prototype.valueOf.call({})));
            out.push(err(() => Number.prototype.toString.call("2")));
            out.push(err(() => Number.prototype.toFixed.call(null, 1)));
            out.push(err(() => Number.prototype.toExponential.call(true)));
            out.push(err(() => Number.prototype.toPrecision.call({})));
            out.push(err(() => Number.prototype.toLocaleString.call("2")));
            out.push(err(() => Boolean.prototype.valueOf.call({})));
            out.push(err(() => Boolean.prototype.toString.call(0)));
            out.push(err(() => Number.prototype.toString.call(new Proxy(new Number(2), {}))));
            out.push(err(() => Number.prototype.valueOf.call(Object(Symbol("x")))));
            out.join("|");
            "#,
        );
        assert_eq!(
            out,
            "1234.5678|1234.5678|1,234.568|1234.57|1.23e+3|1234.6|1000|2.0|1,234.5|false|true|false|TypeError|TypeError|TypeError|TypeError|TypeError|TypeError|TypeError|TypeError|TypeError|TypeError",
            "stress_gc={stress_gc}"
        );
    }
}

#[test]
fn symbol_wrapper_methods_and_constructor() {
    for stress_gc in [false, true] {
        let mut rt = make_rt(stress_gc);
        let realm = rt.default_realm();
        let out = eval_string(
            &mut rt,
            realm,
            r#"
            var out = [];
            const sym = Symbol("wrapped");
            const w = Object(sym);
            out.push(typeof Symbol("x"), typeof w, w instanceof Symbol);
            out.push(Object.prototype.toString.call(w), Object.prototype.toString.call(Symbol.prototype));
            out.push(w.valueOf() === sym, w.toString(), w.description);
            out.push(Symbol.prototype.valueOf.call(w) === sym, Symbol.prototype.toString.call(w));
            const descDesc = Object.getOwnPropertyDescriptor(Symbol.prototype, "description");
            out.push(descDesc.get.name, descDesc.get.length, descDesc.set, descDesc.enumerable, descDesc.configurable);
            const tagDesc = Object.getOwnPropertyDescriptor(Symbol.prototype, Symbol.toStringTag);
            out.push(tagDesc.value, tagDesc.writable, tagDesc.enumerable, tagDesc.configurable);
            const toPrim = Symbol.prototype[Symbol.toPrimitive];
            const toPrimDesc = Object.getOwnPropertyDescriptor(Symbol.prototype, Symbol.toPrimitive);
            out.push(typeof toPrim, toPrim.name, toPrim.length, toPrim.call(w) === sym, toPrim.call(sym) === sym);
            out.push(toPrimDesc.writable, toPrimDesc.enumerable, toPrimDesc.configurable);
            out.push(Symbol.length, Symbol.name, Symbol.prototype.constructor === Symbol);
            const err = (fn) => {
                try {
                    fn();
                    return "no";
                } catch (e) {
                    return e.name;
                }
            };
            out.push(err(() => new Symbol("x")));
            out.push(err(() => Symbol.prototype.valueOf()));
            out.push(err(() => Symbol.prototype.toString.call({})));
            out.push(err(() => Symbol.prototype.description));
            out.push(err(() => Symbol.prototype.valueOf.call({})));
            out.push(err(() => Object(Symbol("x")).valueOf.call({})));
            out.push(err(() => toPrim.call({})));
            out.push(Object.getOwnPropertyNames(w).length, Object.keys(w).length);
            out.push(Object.prototype.hasOwnProperty.call(w, "\0primitive"), w["\0primitive"] === undefined);
            out.push(JSON.stringify(w));
            out.push(err(() => String(w)), w == sym, w === sym);
            out.push(err(() => w + ""));
            out.push(err(() => structuredClone(w)));
            out.push(Object(Symbol()).description === undefined, String(Symbol()));
            out.push(err(() => String(Object(Symbol()))));
            out.join("|");
            "#,
        );
        assert_eq!(
            out,
            "symbol|object|true|[object Symbol]|[object Symbol]|true|Symbol(wrapped)|wrapped|true|Symbol(wrapped)|get description|0||false|true|Symbol|false|false|true|function|[Symbol.toPrimitive]|1|true|true|false|false|true|0|Symbol|true|TypeError|TypeError|TypeError|TypeError|TypeError|TypeError|TypeError|0|0|false|true|{}|TypeError|true|false|TypeError|TypeError|true|Symbol()|TypeError",
            "stress_gc={stress_gc}"
        );
    }
}

#[test]
fn object_primitive_wrappers_and_coercion() {
    for stress_gc in [false, true] {
        let mut rt = make_rt(stress_gc);
        let realm = rt.default_realm();
        let out = eval_string(
            &mut rt,
            realm,
            r#"
            var out = [];
            const num = Object(2);
            const bool = Object(true);
            out.push(typeof num, num instanceof Number, num.valueOf(), Number.prototype.toString.call(num));
            out.push(typeof bool, bool instanceof Boolean, bool.valueOf(), Boolean.prototype.toString.call(bool));
            out.push(Object.prototype.toString.call(num), Object.prototype.toString.call(bool));
            out.push(num + 1, num * 3, num == 2, num === 2, bool == true, bool === true);
            out.push(String(num), String(bool), `${num}${bool}`);
            out.push(Number(new Number(7)), Number(Object(8)), new Number(10n).valueOf(), Number(10n));
            out.push(isNaN(new Number(2)), isFinite(new Number(2)), parseInt(Object(42)));
            out.push(Boolean(new Boolean(false)), Boolean(Object(false)));
            out.push(Number.prototype.valueOf.call(num), Boolean.prototype.valueOf.call(bool));
            out.push(Object.is(new Number(-0).valueOf(), -0));
            const err = (fn) => {
                try {
                    fn();
                    return "no";
                } catch (e) {
                    return e.name;
                }
            };
            out.push(err(() => Number(Symbol("s"))), err(() => new Number(Symbol("s"))), err(() => +Object(Symbol("s"))));
            out.push(new Number(2).valueOf() === 2, new Boolean(false).valueOf() === false);
            out.join("|");
            "#,
        );
        assert_eq!(
            out,
            "object|true|2|2|object|true|true|true|[object Number]|[object Boolean]|3|6|true|false|true|false|2|true|2true|7|8|10|10|false|true|42|true|true|2|true|true|TypeError|TypeError|TypeError|true|true",
            "stress_gc={stress_gc}"
        );
    }
}

#[test]
fn wrapper_json_and_structured_clone() {
    for stress_gc in [false, true] {
        let mut rt = make_rt(stress_gc);
        let realm = rt.default_realm();
        let out = eval_string(
            &mut rt,
            realm,
            r#"
            var out = [];
            const num = Object.assign(new Number(3), { extra: 1 });
            const bool = new Boolean(false);
            const symW = Object(Symbol("s"));
            const strW = new String("hi");
            out.push(JSON.stringify(num), JSON.stringify(bool), JSON.stringify([new Number(2), bool, symW]), JSON.stringify({ n: new Number(2), b: bool, s: symW }));
            out.push(JSON.stringify(new Number(2), (k, v) => v instanceof Number ? v.valueOf() * 10 : v));
            out.push(JSON.stringify(new Number(NaN)), JSON.stringify(new Number(Infinity)));
            out.push(JSON.stringify(strW));
            const err = (fn) => {
                try {
                    fn();
                    return "no";
                } catch (e) {
                    return e.name;
                }
            };
            out.push(err(() => JSON.stringify(Object(2n))));
            const cn = structuredClone(num);
            out.push(typeof cn, cn instanceof Number, cn.valueOf(), cn.extra === undefined);
            const cb = structuredClone(bool);
            out.push(typeof cb, cb instanceof Boolean, cb.valueOf());
            const cs = structuredClone(strW);
            out.push(typeof cs, cs instanceof String, cs.valueOf());
            const cbi = structuredClone(Object(2n));
            out.push(typeof cbi, cbi.valueOf() === 2n, Object.prototype.toString.call(cbi));
            out.push(err(() => structuredClone(symW)));
            out.push(err(() => structuredClone(new Proxy(new Number(2), {}))));
            out.push(Object.prototype.toString.call(new Proxy(new Number(2), {})), JSON.stringify(new Proxy(new Number(2), {})));
            out.join("|");
            "#,
        );
        assert_eq!(
            out,
            "3|false|[2,false,{}]|{\"n\":2,\"b\":false,\"s\":{}}|20|null|null|\"hi\"|TypeError|object|true|3|true|object|true|false|object|true|hi|object|true|[object BigInt]|TypeError|TypeError|[object Object]|{}",
            "stress_gc={stress_gc}"
        );
    }
}

#[test]
fn wrapper_descriptors_proxy_and_hidden_slot_invisibility() {
    for stress_gc in [false, true] {
        let mut rt = make_rt(stress_gc);
        let realm = rt.default_realm();
        let out = eval_string(
            &mut rt,
            realm,
            r#"
            var out = [];
            const num = new Number(2);
            const bool = new Boolean(false);
            out.push(Object.getOwnPropertyNames(num).join(","), Object.getOwnPropertyNames(bool).join(","));
            out.push(Object.getOwnPropertySymbols(num).length, Reflect.ownKeys(num).length);
            out.push(Object.prototype.hasOwnProperty.call(num, "\0primitive"), num["\0primitive"] === undefined, ("\0primitive" in num));
            out.push(Object.getOwnPropertyDescriptor(num, "\0primitive") === undefined);
            Object.defineProperty(num, "x", { value: 7, enumerable: true, configurable: true, writable: true });
            out.push(Object.keys(num).join(","), num.x, JSON.stringify(num), structuredClone(num).valueOf(), structuredClone(num).x === undefined);
            out.push(Object.isFrozen(Object.freeze(new Number(2))), Object.isSealed(Object.seal(new Boolean(false))));
            out.push(Object.prototype.toString.call(Number.prototype), Object.prototype.toString.call(Boolean.prototype), Object.prototype.toString.call(Symbol.prototype));
            out.push(Reflect.ownKeys(Symbol.prototype).map(String).sort().join(","));
            const p = new Proxy(num, {});
            out.push(Object.prototype.toString.call(p), JSON.stringify(p));
            const err = (fn) => {
                try {
                    fn();
                    return "no";
                } catch (e) {
                    return e.name;
                }
            };
            out.push(err(() => Number.prototype.valueOf.call(p)));
            out.push(err(() => structuredClone(p)));
            out.join("|");
            "#,
        );
        assert_eq!(
            out,
            "||0|0|false|true|false|true|x|7|2|2|true|true|true|[object Number]|[object Boolean]|[object Symbol]|Symbol(Symbol.toPrimitive),Symbol(Symbol.toStringTag),constructor,description,toString,valueOf|[object Object]|{\"x\":7}|TypeError|TypeError",
            "stress_gc={stress_gc}"
        );
    }
}

#[test]
fn wrapper_gc_retention_format_and_host_interaction() {
    for stress_gc in [false, true] {
        let mut rt = make_rt(stress_gc);
        let realm = rt.default_realm();
        let wrapper = eval_value(
            &mut rt,
            realm,
            r#"
            globalThis.keepNum = new Number(12.5);
            globalThis.keepBool = new Boolean(true);
            globalThis.keepSym = Object(Symbol("gc"));
            keepNum;
            "#,
        );
        assert_eq!(rt.format_value(wrapper), "12.5");
        rt.collect_garbage();
        let out = eval_string(
            &mut rt,
            realm,
            r#"
            [
                keepNum.valueOf(),
                keepBool.valueOf(),
                keepSym.valueOf().description,
                Object.prototype.toString.call(keepNum),
                Object.prototype.toString.call(keepBool),
                Object.prototype.toString.call(keepSym),
                JSON.stringify(keepNum),
                structuredClone(keepNum).valueOf(),
            ].join("|");
            "#,
        );
        assert_eq!(
            out, "12.5|true|gc|[object Number]|[object Boolean]|[object Symbol]|12.5|12.5",
            "stress_gc={stress_gc}"
        );
        eval_value(
            &mut rt,
            realm,
            "console.log(new Number(2), new Boolean(false), Object(Symbol('x')));",
        );
    }
}

#[test]
fn symbol_wrapper_implicit_string_coercion_matches_node() {
    for stress_gc in [false, true] {
        let mut rt = make_rt(stress_gc);
        let realm = rt.default_realm();
        let out = eval_string(
            &mut rt,
            realm,
            r#"
            var out = [];
            const w = Object(Symbol("x"));
            const err = (fn) => {
                try {
                    fn();
                    return "no";
                } catch (e) {
                    return e.name;
                }
            };
            out.push(err(() => String(w)));
            out.push(err(() => `${w}`));
            out.push(err(() => w + ""));
            out.push(err(() => Number(w)));
            out.push(Boolean(w));
            out.push(w.toString());
            out.push(String(Symbol("x")));
            out.push(Symbol.prototype.toString.call(w));
            out.push(Object(Symbol("x")).toString());
            out.push(err(() => new String(w)));
            out.push(err(() => new String(Symbol("x"))));
            out.push(err(() => String({ [Symbol.toPrimitive]() { return Symbol("y"); } })));
            out.push(err(() => new String({ [Symbol.toPrimitive]() { return Symbol("y"); } })));
            out.push(err(() => [w].join()));
            out.push(err(() => [Symbol("x")].join()));
            out.push(err(() => `${Symbol("x")}`));
            out.push(err(() => String.raw`${Symbol("x")}`));
            out.push(err(() => String.raw`${w}`));
            const savedDesc = Object.getOwnPropertyDescriptor(Symbol.prototype, Symbol.toPrimitive);
            delete Symbol.prototype[Symbol.toPrimitive];
            out.push(String(w));
            Object.defineProperty(Symbol.prototype, Symbol.toPrimitive, savedDesc);
            out.push(err(() => String(w)));
            out.join("|");
            "#,
        );
        assert_eq!(
            out,
            "TypeError|TypeError|TypeError|TypeError|true|Symbol(x)|Symbol(x)|Symbol(x)|Symbol(x)|TypeError|TypeError|TypeError|TypeError|TypeError|TypeError|TypeError|TypeError|TypeError|Symbol(x)|TypeError",
            "stress_gc={stress_gc}"
        );
    }
}

#[test]
fn wrapper_node_v22_differential_cases() {
    for stress_gc in [false, true] {
        let mut rt = make_rt(stress_gc);
        let realm = rt.default_realm();
        let out = eval_string(
            &mut rt,
            realm,
            r#"
            var out = [];
            out.push(typeof new Number(2), new Number(2) instanceof Number, Object.prototype.toString.call(new Number(2)));
            out.push(typeof new Boolean(false), new Boolean(false) instanceof Boolean, Object.prototype.toString.call(new Boolean(false)));
            out.push(Object.prototype.toString.call(Object(Symbol("x"))), Object(Symbol("x")).toString(), Object(Symbol("x")).description);
            out.push(JSON.stringify(new Number(2)), JSON.stringify(new Boolean(false)), JSON.stringify([new Number(2), new Boolean(true)]));
            out.push(new Number(1234.5678).toFixed(2), new Number(1234.5678).toExponential(2), new Number(1234.5678).toPrecision(5), new Number(1234.5678).toLocaleString());
            out.push(new Number(2) + 1, new Boolean(false) + "", new Number(2) == 2, new Boolean(false) == false);
            const c = structuredClone(new Number(2));
            out.push(typeof c, c instanceof Number, c.valueOf());
            out.join("|");
            "#,
        );
        assert_eq!(
            out,
            "object|true|[object Number]|object|true|[object Boolean]|[object Symbol]|Symbol(x)|x|2|false|[2,true]|1234.57|1.23e+3|1234.6|1,234.568|3|false|true|true|object|true|2",
            "stress_gc={stress_gc}"
        );
    }
}
