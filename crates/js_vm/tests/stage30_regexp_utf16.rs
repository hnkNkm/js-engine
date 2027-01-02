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
    const S = "a" + HI + "b";
"#;

#[test]
fn lone_surrogate_inputs_match_and_capture_exactly() {
    let src = format!(
        r#"{PRELUDE}
        const m = /(.)b/.exec(S);
        const md = /(.)b/d.exec(S);
        const all = S.match(/./g);
        const allu = S.match(/./gu);
        const lit = S.match(/\uD801/);
        const ctor = S.match(new RegExp(HI));
        const strSearch = S.match(HI);
        const cls = S.match(new RegExp("[\\uD800-\\uDFFF]"));
        const globalRe = /(.)/g;
        const g1 = globalRe.exec(S);
        const li1 = globalRe.lastIndex;
        const g2 = globalRe.exec(S);
        const li2 = globalRe.lastIndex;
        const g3 = globalRe.exec(S);
        const li3 = globalRe.lastIndex;
        const g4 = globalRe.exec(S);
        const li4 = globalRe.lastIndex;
        [
            m[0], m[1], m.index, m.input,
            md.indices[0][0], md.indices[0][1], md.indices[1][0], md.indices[1][1],
            ...all, ...allu, ...lit, ...ctor, ...strSearch, ...cls,
            g1.index, g1[1], li1, g2.index, g2[1], li2, g3.index, g3[1], li3,
            String(g4), li4,
            S.search(/b/), String(/./.test(S)), String(/\uD801/.test(S)),
        ].map((x) => String(x))
        "#
    );
    let expected: Vec<Vec<u16>> = vec![
        [vec![0xD801], u("b")].concat(),
        vec![0xD801],
        u("1"),
        [u("a"), vec![0xD801], u("b")].concat(),
        u("1"),
        u("3"),
        u("1"),
        u("2"),
        u("a"),
        vec![0xD801],
        u("b"),
        u("a"),
        vec![0xD801],
        u("b"),
        vec![0xD801],
        vec![0xD801],
        vec![0xD801],
        vec![0xD801],
        u("0"),
        u("a"),
        u("1"),
        u("1"),
        vec![0xD801],
        u("2"),
        u("2"),
        u("b"),
        u("3"),
        u("null"),
        u("0"),
        u("2"),
        u("true"),
        u("true"),
    ];
    for stress_gc in [false, true] {
        assert_eq!(eval_array_units(&src, stress_gc), expected);
    }
}

#[test]
fn regexp_string_methods_preserve_lone_surrogates() {
    let src = format!(
        r#"{PRELUDE}
        const replaced = S.replace(/./g, (m, off, str) =>
            m.charCodeAt(0).toString(16) + "@" + off + ":" + str.length);
        const rep2 = S.replace(/(.)/g, "<$1>");
        const split = S.split(/./);
        const matches = [...S.matchAll(/(.)/g)].map((x) =>
            x[0] + "@" + x.index + ":" + x[1]);
        const all = S.match(/./g);
        [
            replaced, rep2, ...split, ...matches, ...all,
            S.replace(/\uD801/, "X"),
            S.replace(new RegExp(HI), "Y"),
            S.split(/\uD801/).join("|"),
        ].map((x) => String(x))
        "#
    );
    let expected: Vec<Vec<u16>> = vec![
        u("61@0:3d801@1:362@2:3"),
        [u("<a><"), vec![0xD801], u("><b>")].concat(),
        u(""),
        u(""),
        u(""),
        u(""),
        u("a@0:a"),
        [vec![0xD801], u("@1:"), vec![0xD801]].concat(),
        u("b@2:b"),
        u("a"),
        vec![0xD801],
        u("b"),
        u("aXb"),
        u("aYb"),
        u("a|b"),
    ];
    for stress_gc in [false, true] {
        assert_eq!(eval_array_units(&src, stress_gc), expected);
    }
}

#[test]
fn astral_input_uses_code_units_unless_unicode_flag() {
    let src = format!(
        r#"{PRELUDE}
        const T = "a" + PAIR + "b";
        const non = T.match(/./g);
        const uni = T.match(/./gu);
        const nonPair = /(.)b/.exec(T);
        const uniPair = /(.)b/u.exec(T);
        const classNon = T.match(/[\uD83D\uDE00]/g);
        const classUni = T.match(/[\uD83D\uDE00]/gu);
        [
            ...non, ...uni,
            nonPair[0], nonPair[1], nonPair.index,
            uniPair[0], uniPair[1], uniPair.index,
            ...classNon, ...classUni,
        ].map((x) => String(x))
        "#
    );
    let expected: Vec<Vec<u16>> = vec![
        u("a"),
        vec![0xD83D],
        vec![0xDE00],
        u("b"),
        u("a"),
        vec![0xD83D, 0xDE00],
        u("b"),
        vec![0xDE00, 0x62],
        vec![0xDE00],
        u("2"),
        [vec![0xD83D, 0xDE00], u("b")].concat(),
        vec![0xD83D, 0xDE00],
        u("1"),
        vec![0xD83D],
        vec![0xDE00],
        vec![0xD83D, 0xDE00],
    ];
    for stress_gc in [false, true] {
        assert_eq!(eval_array_units(&src, stress_gc), expected);
    }
}
