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

const PRELUDE: &str = r#"
    const HI = "\uD801";
    const LO = "\uDC00";
    const PAIR = "\uD83D\uDE00";
    const S = "a" + HI + PAIR + LO + "b";
"#;

#[test]
fn spread_and_array_from_preserve_lone_surrogates() {
    let src = format!(
        r#"{PRELUDE}
        const spread = [...S];
        const from = Array.from(S);
        [spread.length, ...spread, from.length, ...from].map((x) => String(x))
        "#
    );
    let expected: Vec<Vec<u16>> = vec![
        u("5"),
        u("a"),
        vec![0xD801],
        vec![0xD83D, 0xDE00],
        vec![0xDC00],
        u("b"),
        u("5"),
        u("a"),
        vec![0xD801],
        vec![0xD83D, 0xDE00],
        vec![0xDC00],
        u("b"),
    ];
    for stress_gc in [false, true] {
        assert_eq!(eval_array_units(&src, stress_gc), expected);
    }
}

#[test]
fn indexing_and_own_descriptors_preserve_lone_surrogates() {
    let src = format!(
        r#"{PRELUDE}
        const W = new String(S);
        const d = Object.getOwnPropertyDescriptor(S, "1").value;
        const wd = Object.getOwnPropertyDescriptor(W, "4").value;
        [
            S.length,
            S[0], S[1], S[2], S[3], S[4], S[5],
            d,
            W.length,
            W[1], W[4],
            wd,
            String.prototype.toString.call(W),
            W.charAt(1),
            W.slice(1, 2),
            S.at(1),
            Object.getOwnPropertyNames(S).join(","),
            Object.getOwnPropertyNames(W).join(","),
            S[6] === undefined,
            S[-1] === undefined,
        ].map((x) => String(x))
        "#
    );
    let mut expected: Vec<Vec<u16>> = vec![
        u("6"),
        u("a"),
        vec![0xD801],
        vec![0xD83D],
        vec![0xDE00],
        vec![0xDC00],
        u("b"),
        vec![0xD801],
        u("6"),
        vec![0xD801],
        vec![0xDC00],
        vec![0xDC00],
        vec![0x61, 0xD801, 0xD83D, 0xDE00, 0xDC00, 0x62],
        vec![0xD801],
        vec![0xD801],
        vec![0xD801],
    ];
    expected.push(u("0,1,2,3,4,5,length"));
    expected.push(u("0,1,2,3,4,5,length"));
    expected.push(u("true"));
    expected.push(u("true"));
    for stress_gc in [false, true] {
        assert_eq!(eval_array_units(&src, stress_gc), expected);
    }
}

#[test]
fn object_spread_rest_and_property_keys_preserve_lone_surrogates() {
    let src = format!(
        r#"{PRELUDE}
        const src = {{}};
        src[HI] = 1;
        src[PAIR] = 2;
        src.x = 3;
        const copy = {{...src}};
        const {{x, ...rest}} = src;
        const stringCopy = {{...S}};
        const {{0: first, ...stringRest}} = S;
        const keyObj = {{ toString() {{ return HI; }} }};
        const computed = {{ [HI]: 5, [PAIR]: 6 }};
        const keyed = {{}};
        keyed[keyObj] = 7;
        const keyedLiteral = {{ [keyObj]: 8 }};
        [
            ...Object.keys(copy),
            copy[HI], copy[PAIR], copy.x,
            ...Object.keys(rest),
            rest[HI], rest[PAIR],
            stringCopy[1], stringCopy[4],
            first,
            stringRest[1], stringRest[4],
            ...Object.keys(computed),
            computed[HI], computed[PAIR],
            ...Object.keys(keyed),
            keyed[HI],
            ...Object.keys(keyedLiteral),
            keyedLiteral[HI],
        ].map((x) => String(x))
        "#
    );
    let expected: Vec<Vec<u16>> = vec![
        vec![0xD801],
        vec![0xD83D, 0xDE00],
        u("x"),
        u("1"),
        u("2"),
        u("3"),
        vec![0xD801],
        vec![0xD83D, 0xDE00],
        u("1"),
        u("2"),
        vec![0xD801],
        vec![0xDC00],
        u("a"),
        vec![0xD801],
        vec![0xDC00],
        vec![0xD801],
        vec![0xD83D, 0xDE00],
        u("5"),
        u("6"),
        vec![0xD801],
        u("7"),
        vec![0xD801],
        u("8"),
    ];
    for stress_gc in [false, true] {
        assert_eq!(eval_array_units(&src, stress_gc), expected);
    }
}

#[test]
fn semantic_string_conversions_preserve_lone_surrogates() {
    let src = format!(
        r#"{PRELUDE}
        const obj = {{ toString() {{ return HI; }} }};
        const primObj = {{ [Symbol.toPrimitive]() {{ return HI; }} }};
        const W = new String(S);
        const raw = JSON.parse('"' + HI + '"');
        const escaped = JSON.parse('"\\uD801"');
        const rawKey = JSON.parse('{{"' + HI + '": 9}}');
        [
            String(obj),
            "x" + obj,
            obj + "x",
            `${{obj}}`,
            String(primObj),
            primObj + "",
            String.prototype.toString.call(W),
            Object.prototype.toLocaleString.call(HI),
            Object.prototype.toString.call({{ [Symbol.toStringTag]: HI }}),
            JSON.stringify(HI),
            raw,
            escaped,
            ...Object.keys(rawKey),
            rawKey[HI],
        ].map((x) => String(x))
        "#
    );
    let expected: Vec<Vec<u16>> = vec![
        vec![0xD801],
        [u("x"), vec![0xD801]].concat(),
        [vec![0xD801], u("x")].concat(),
        vec![0xD801],
        vec![0xD801],
        vec![0xD801],
        vec![0x61, 0xD801, 0xD83D, 0xDE00, 0xDC00, 0x62],
        vec![0xD801],
        [u("[object "), vec![0xD801], u("]")].concat(),
        u("\"\\ud801\""),
        vec![0xD801],
        vec![0xD801],
        vec![0xD801],
        u("9"),
    ];
    for stress_gc in [false, true] {
        assert_eq!(eval_array_units(&src, stress_gc), expected);
    }
}

#[test]
fn runtime_string_read_helpers_keep_display_lossy_and_units_exact() {
    let mut rt = make_rt(false);
    let realm = rt.default_realm();
    let val = eval_value(&mut rt, realm, r#""a\uD801b""#);
    assert_eq!(rt.read_string_units(val), Some(vec![0x61, 0xD801, 0x62]));
    let lossy = rt.read_string_value(val).expect("string value");
    assert_eq!(lossy, "a\u{FFFD}b");
    assert_eq!(rt.format_value(val), "a\u{FFFD}b");
    assert_eq!(rt.read_string_units(js_vm::JsValue::from_int32(1)), None);
}
