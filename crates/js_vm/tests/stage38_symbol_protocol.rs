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
fn well_known_symbol_descriptions_and_to_primitive_protocol_match_node() {
    let wk_desc = "Symbol.iterator,Symbol.asyncIterator,Symbol.match,Symbol.matchAll,Symbol.replace,Symbol.search,Symbol.split,Symbol.hasInstance,Symbol.isConcatSpreadable,Symbol.species,Symbol.toPrimitive,Symbol.toStringTag,Symbol.unscopables";
    let wk_str = "Symbol(Symbol.iterator),Symbol(Symbol.asyncIterator),Symbol(Symbol.match),Symbol(Symbol.matchAll),Symbol(Symbol.replace),Symbol(Symbol.search),Symbol(Symbol.split),Symbol(Symbol.hasInstance),Symbol(Symbol.isConcatSpreadable),Symbol(Symbol.species),Symbol(Symbol.toPrimitive),Symbol(Symbol.toStringTag),Symbol(Symbol.unscopables)";
    let all_true = "true,true,true,true,true,true,true,true,true";
    let t = "TypeError";
    let mut parts = vec![
        wk_desc,
        wk_str,
        wk_str,
        wk_desc,
        wk_str,
        "x",
        "Symbol(x)",
        "Symbol(x)",
        "x",
        "undefined",
        "Symbol()",
        "Symbol()",
        "true",
        "reg",
        "Symbol(reg)",
        "Symbol(reg)",
        "reg",
        "true",
        "",
        "Symbol()",
        "",
        "undefined",
        "Symbol(undefined)",
        all_true,
        all_true,
        "true",
        "true",
        "true",
        "[Symbol.toPrimitive]",
        "1",
        "Symbol(x)",
    ];
    parts.extend(std::iter::repeat_n(t, 20));
    parts.extend(["Symbol(x)", "x", "[object Symbol]"]);
    let expected = parts.join("|");
    for stress_gc in [false, true] {
        let mut rt = make_rt(stress_gc);
        let realm = rt.default_realm();
        let out = eval_string(
            &mut rt,
            realm,
            r#"
            var out = [];
            const wellKnown = [
                ["iterator", Symbol.iterator],
                ["asyncIterator", Symbol.asyncIterator],
                ["match", Symbol.match],
                ["matchAll", Symbol.matchAll],
                ["replace", Symbol.replace],
                ["search", Symbol.search],
                ["split", Symbol.split],
                ["hasInstance", Symbol.hasInstance],
                ["isConcatSpreadable", Symbol.isConcatSpreadable],
                ["species", Symbol.species],
                ["toPrimitive", Symbol.toPrimitive],
                ["toStringTag", Symbol.toStringTag],
                ["unscopables", Symbol.unscopables],
            ];
            out.push(wellKnown.map(([name, sym]) => sym.description).join(","));
            out.push(wellKnown.map(([name, sym]) => sym.toString()).join(","));
            out.push(wellKnown.map(([name, sym]) => String(sym)).join(","));
            out.push(wellKnown.map(([name, sym]) => Object(sym).description).join(","));
            out.push(wellKnown.map(([name, sym]) => Object(sym).toString()).join(","));

            const custom = Symbol("x");
            const empty = Symbol();
            const reg = Symbol.for("reg");
            out.push(custom.description, custom.toString(), String(custom), Object(custom).description);
            out.push(String(empty.description), empty.toString(), String(empty), Object(empty).description === undefined);
            out.push(reg.description, reg.toString(), String(reg), Symbol.keyFor(reg), Symbol.keyFor(custom) === undefined);
            out.push(Symbol.for("").description, Symbol.for("").toString(), Symbol.keyFor(Symbol.for("")));
            out.push(Symbol.for().description, Symbol.for().toString());

            const s = Symbol("x");
            const w = Object(s);
            const hints = ["string", "number", "default", "bad", undefined, null, 123, {}, Symbol("hint")];
            out.push(hints.map((h) => s[Symbol.toPrimitive](h) === s).join(","));
            out.push(hints.map((h) => w[Symbol.toPrimitive](h) === s).join(","));
            const badHint = { toString() { throw new Error("hint must not be coerced"); } };
            out.push(s[Symbol.toPrimitive](badHint) === s, w[Symbol.toPrimitive](badHint) === s);
            out.push(Symbol.prototype[Symbol.toPrimitive].call(w) === s);
            out.push(Symbol.prototype[Symbol.toPrimitive].name, Symbol.prototype[Symbol.toPrimitive].length);

            const err = (fn) => { try { fn(); return "no"; } catch (e) { return e.name; } };
            out.push(String(s), err(() => String(w)), err(() => `${s}`), err(() => `${w}`));
            out.push(err(() => s + ""), err(() => w + ""), err(() => "" + s), err(() => "" + w));
            out.push(err(() => +s), err(() => +w), err(() => Number(s)), err(() => Number(w)));
            out.push(err(() => [s].join()), err(() => [w].join()));
            out.push(err(() => String.raw`${s}`), err(() => String.raw`${w}`));
            out.push(err(() => new String(s)), err(() => new String(w)));
            out.push(err(() => Symbol.prototype[Symbol.toPrimitive].call({})));
            out.push(err(() => Symbol.prototype[Symbol.toPrimitive].call("x")));
            out.push(err(() => Symbol.prototype.description.call({})));
            out.push(w.toString(), w.description, Object.prototype.toString.call(w));
            out.join("|");
            "#,
        );
        assert_eq!(out, expected, "stress_gc={stress_gc}");
    }
}
