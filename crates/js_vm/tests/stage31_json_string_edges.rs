use js_vm::string::js_string_utf16;
use js_vm::{BufferHostHooks, RealmId, Runtime};

fn make_rt(stress_gc: bool) -> Runtime {
    let mut rt = Runtime::new(Box::new(BufferHostHooks::default()));
    rt.set_stress_gc(stress_gc);
    rt
}

fn eval_value(rt: &mut Runtime, realm: RealmId, src: &str) -> js_vm::JsValue {
    rt.eval_script(realm, src, false)
        .unwrap_or_else(|e| panic!("eval failed: {} for {src}", rt.format_error(&e)))
}

fn eval_array_units(src: &str, stress_gc: bool) -> Vec<Vec<u16>> {
    let mut rt = make_rt(stress_gc);
    let realm = rt.default_realm();
    let val = eval_value(&mut rt, realm, src);
    let values = rt.read_array_values(val).expect("expected array result");
    values
        .into_iter()
        .map(|v| js_string_utf16(&rt, v).expect("expected string array element"))
        .collect()
}

fn u(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

fn json_obj_indent(gap: &[u16]) -> Vec<u16> {
    let mut out = u("{\n");
    out.extend_from_slice(gap);
    out.extend(u("\"a\": 1\n}"));
    out
}

fn json_nested_indent(gap: &[u16]) -> Vec<u16> {
    let mut out = u("{\n");
    out.extend_from_slice(gap);
    out.extend(u("\"a\": [\n"));
    out.extend_from_slice(gap);
    out.extend_from_slice(gap);
    out.extend(u("1\n"));
    out.extend_from_slice(gap);
    out.extend(u("]\n}"));
    out
}

#[test]
fn json_stringify_indentation_preserves_utf16_and_clamps() {
    let src = r#"
        const HI = "\uD801";
        const LO = "\uDC00";
        const PAIR = "\uD83D\uDE00";
        const w = new String("xx");
        w.toString = () => HI;
        const objSpace = { toString() { return HI; } };
        const nine = "123456789";
        [
            JSON.stringify({ a: 1 }, null, HI),
            JSON.stringify({ a: 1 }, null, HI + LO),
            JSON.stringify({ a: 1 }, null, PAIR),
            JSON.stringify({ a: 1 }, null, new String(LO)),
            JSON.stringify({ a: 1 }, null, w),
            JSON.stringify({ a: 1 }, null, objSpace),
            JSON.stringify({ a: 1 }, null, 2),
            JSON.stringify({ a: 1 }, null, 10),
            JSON.stringify({ a: 1 }, null, 100),
            JSON.stringify({ a: 1 }, null, 0),
            JSON.stringify({ a: 1 }, null, -1),
            JSON.stringify({ a: 1 }, null, 1.9),
            JSON.stringify({ a: 1 }, null, NaN),
            JSON.stringify({ a: 1 }, null, "123456789012345"),
            JSON.stringify({ a: 1 }, null, HI.repeat(12)),
            JSON.stringify({ a: [1] }, null, HI),
            JSON.stringify({ a: 1 }, null, nine + HI + LO),
        ].map((x) => String(x))
    "#;
    let hi = [0xD801u16];
    let lo = [0xDC00u16];
    let pair = [0xD83Du16, 0xDE00u16];
    let ten_spaces = u("          ");
    let mut ten_hi = Vec::new();
    for _ in 0..10 {
        ten_hi.extend_from_slice(&hi);
    }
    let mut nine_hi = u("123456789");
    nine_hi.extend_from_slice(&hi);
    let mut hi_lo = Vec::new();
    hi_lo.extend_from_slice(&hi);
    hi_lo.extend_from_slice(&lo);

    let expected: Vec<Vec<u16>> = vec![
        json_obj_indent(&hi),
        json_obj_indent(&hi_lo),
        json_obj_indent(&pair),
        json_obj_indent(&lo),
        json_obj_indent(&hi),
        u("{\"a\":1}"),
        json_obj_indent(&u("  ")),
        json_obj_indent(&ten_spaces),
        json_obj_indent(&ten_spaces),
        u("{\"a\":1}"),
        u("{\"a\":1}"),
        json_obj_indent(&u(" ")),
        u("{\"a\":1}"),
        json_obj_indent(&u("1234567890")),
        json_obj_indent(&ten_hi),
        json_nested_indent(&hi),
        json_obj_indent(&nine_hi),
    ];
    for stress_gc in [false, true] {
        assert_eq!(eval_array_units(src, stress_gc), expected);
    }
}

#[test]
fn json_stringify_replacer_tojson_and_parse_preserve_surrogates() {
    let src = r#"
        const HI = "\uD801";
        const LO = "\uDC00";
        const log = [];
        const root = JSON.stringify({ a: HI, b: 2 }, function (k, v) {
            log.push(k);
            return k === "b" ? HI : v;
        });
        const rootThis = JSON.stringify({ a: 1 }, function (k, v) {
            return k === "" ? (this[""] && this[""].a === 1 ? "root:" + HI : "bad") : v;
        });
        const toJSONKeys = [];
        const obj = { a: { toJSON(k) { toJSONKeys.push(k); return HI; } } };
        const tojson = JSON.stringify(obj);
        const toJSONRoot = JSON.stringify({ toJSON(k) { return k + ":" + HI; } });
        const arrRepl = JSON.stringify(
            { a: HI, b: 2, c: 3 },
            ["a", "b", "a", new String("c"), 2]
        );
        const arrIndex = JSON.stringify([1, 2], function (k, v) {
            return k === "1" ? HI : v;
        });
        const omit = JSON.stringify({ a: 1, b: 2 }, function (k, v) {
            return k === "a" ? undefined : v;
        });
        const nested = JSON.stringify({ a: { b: HI } }, function (k, v) {
            return k === "b" ? HI : v;
        });
        const parsedObj = JSON.parse({ toString() { return "\"" + HI + "\""; } });
        const parsedRaw = JSON.parse("\"" + HI + "\"");
        const parsedEsc = JSON.parse("\"\\uD801\"");
        const parsedKey = JSON.parse("{\"" + HI + "\": 9}");
        [
            root,
            rootThis,
            tojson,
            toJSONRoot,
            arrRepl,
            arrIndex,
            omit,
            nested,
            log.join(","),
            toJSONKeys.join(","),
            parsedObj,
            parsedRaw,
            parsedEsc,
            ...Object.keys(parsedKey),
            parsedKey[HI],
        ].map((x) => String(x))
    "#;
    let expected: Vec<Vec<u16>> = vec![
        u("{\"a\":\"\\ud801\",\"b\":\"\\ud801\"}"),
        u("\"root:\\ud801\""),
        u("{\"a\":\"\\ud801\"}"),
        u("\":\\ud801\""),
        u("{\"a\":\"\\ud801\",\"b\":2,\"c\":3}"),
        u("[1,\"\\ud801\"]"),
        u("{\"b\":2}"),
        u("{\"a\":{\"b\":\"\\ud801\"}}"),
        u(",a,b"),
        u("a"),
        vec![0xD801],
        vec![0xD801],
        vec![0xD801],
        vec![0xD801],
        u("9"),
    ];
    for stress_gc in [false, true] {
        assert_eq!(eval_array_units(src, stress_gc), expected);
    }
}

#[test]
fn string_wrapper_methods_preserve_units_and_type_errors() {
    let src = r#"
        const HI = "\uD801";
        const LO = "\uDC00";
        const S = "a" + HI + "b" + LO;
        const W = new String(S);
        function errName(fn) {
            try { fn(); return "ok"; } catch (e) { return e.name; }
        }
        const it = W[Symbol.iterator]();
        const chars = [];
        for (let r = it.next(); !r.done; r = it.next()) chars.push(r.value);
        [
            String.prototype.valueOf.call(W),
            String.prototype.toString.call(W),
            W.charAt(1),
            W.charCodeAt(1),
            W.codePointAt(1),
            W.slice(1, 2),
            W.substring(1, 2),
            W.substr(1, 1),
            W.at(1),
            W.indexOf(HI),
            W.lastIndexOf(LO),
            W.includes(HI),
            W.startsWith("a" + HI),
            W.endsWith(LO),
            W.split(HI)[0] + "|" + W.split(HI)[1],
            W.replace(HI, LO),
            W.concat(HI),
            W.repeat(2),
            W.padStart(2, HI),
            W.toUpperCase(),
            String.prototype[Symbol.iterator].call(W).next().value,
            String.raw({ raw: [HI, LO] }, W),
            String.raw({ raw: W }, "-"),
            ...chars,
            errName(() => String.prototype.valueOf.call({})),
            errName(() => String.prototype.toString.call(5)),
            errName(() => String.prototype.charAt.call(null, 0)),
            errName(() => String.prototype.slice.call(undefined, 0)),
            errName(() => String.prototype.indexOf.call(null, "a")),
            String.prototype.charAt.call({ toString() { return "x" + HI; } }, 1),
            String.prototype.indexOf.call({ toString() { return "x" + HI; } }, HI),
            String.raw({ raw: ["a", "b"] }, { toString() { return HI; } }),
        ].map((x) => String(x))
    "#;
    let s: Vec<u16> = vec![0x61u16, 0xD801, 0x62, 0xDC00];
    let mut s_twice = s.clone();
    s_twice.extend_from_slice(&s);
    let mut s_hi = s.clone();
    s_hi.push(0xD801);
    let mut split = vec![0x61];
    split.push(0x7C);
    split.push(0x62);
    split.push(0xDC00);
    let replaced = vec![0x61, 0xDC00, 0x62, 0xDC00];
    let upper = vec![0x41, 0xD801, 0x42, 0xDC00];
    let mut raw_wrap = vec![0xD801];
    raw_wrap.extend_from_slice(&s);
    raw_wrap.push(0xDC00);
    let raw_string = vec![0x61, 0x2D, 0xD801, 0x62, 0xDC00];
    let expected: Vec<Vec<u16>> = vec![
        s.clone(),
        s.clone(),
        vec![0xD801],
        u("55297"),
        u("55297"),
        vec![0xD801],
        vec![0xD801],
        vec![0xD801],
        vec![0xD801],
        u("1"),
        u("3"),
        u("true"),
        u("true"),
        u("true"),
        split,
        replaced,
        s_hi,
        s_twice,
        s.clone(),
        upper,
        vec![0x61],
        raw_wrap,
        raw_string,
        vec![0x61],
        vec![0xD801],
        vec![0x62],
        vec![0xDC00],
        u("TypeError"),
        u("TypeError"),
        u("TypeError"),
        u("TypeError"),
        u("TypeError"),
        vec![0xD801],
        u("1"),
        vec![0x61, 0xD801, 0x62],
    ];
    for stress_gc in [false, true] {
        assert_eq!(eval_array_units(src, stress_gc), expected);
    }
}
