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

fn eval_units(src: &str, stress_gc: bool) -> Vec<u16> {
    let mut rt = make_rt(stress_gc);
    let realm = rt.default_realm();
    let val = eval_value(&mut rt, realm, src);
    js_string_utf16(&rt, val).expect("expected string result")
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
    const HI = "\uD83D";
    const LO = "\uDE00";
    const PAIR = "\uD83D\uDE00";
"#;

#[test]
fn search_methods_preserve_lone_surrogates() {
    let src = format!(
        r#"{PRELUDE}
        const S = "a" + HI + LO + "b";
        [
            S.indexOf(LO),
            S.indexOf(HI),
            S.indexOf(PAIR),
            S.lastIndexOf(LO),
            S.lastIndexOf(HI),
            S.lastIndexOf(PAIR),
            S.includes(PAIR),
            S.includes("a" + LO),
            S.startsWith("a" + HI),
            S.endsWith(LO + "b"),
            S.startsWith(LO, 2),
            S.endsWith(HI, 2),
            S.includes(PAIR, 1),
            S.includes(PAIR, 2),
        ].join("|")
        "#
    );
    let expected = "2|1|1|2|1|1|true|false|true|true|true|true|true|false";
    for stress_gc in [false, true] {
        assert_eq!(eval_units(&src, stress_gc), u(expected));
    }
}

#[test]
fn trim_methods_preserve_surrogates_and_use_code_point_whitespace() {
    let src = format!(
        r#"{PRELUDE}
        [
            (" \t\n" + HI + " " + LO + "\uFEFF").trim(),
            (" \uFEFF" + HI + "  ").trimStart(),
            ("  " + LO + " \t").trimEnd(),
            ("\u0085" + HI).trim(),
            ("\u00A0" + HI + "\u2028").trim(),
            ("   ").trim(),
        ]
        "#
    );
    let expected = vec![
        vec![0xD83D, 0x20, 0xDE00],
        vec![0xD83D, 0x20, 0x20],
        vec![0x20, 0x20, 0xDE00],
        vec![0x0085, 0xD83D],
        vec![0xD83D],
        vec![],
    ];
    for stress_gc in [false, true] {
        assert_eq!(eval_array_units(&src, stress_gc), expected);
    }
}

#[test]
fn case_methods_preserve_lone_surrogates() {
    let src = format!(
        r#"{PRELUDE}
        [
            ("a" + HI + "b" + LO + "c").toUpperCase(),
            ("A" + HI + "B" + LO + "C").toLowerCase(),
            (HI + LO).toUpperCase(),
            (HI + LO).toLowerCase(),
            "ß".toUpperCase(),
            (PAIR + "x").toUpperCase(),
        ]
        "#
    );
    let expected: Vec<Vec<u16>> = vec![
        [u("A"), vec![0xD83D], u("B"), vec![0xDE00], u("C")].concat(),
        [u("a"), vec![0xD83D], u("b"), vec![0xDE00], u("c")].concat(),
        vec![0xD83D, 0xDE00],
        vec![0xD83D, 0xDE00],
        u("SS"),
        vec![0xD83D, 0xDE00, 0x58],
    ];
    for stress_gc in [false, true] {
        assert_eq!(eval_array_units(&src, stress_gc), expected);
    }
}

#[test]
fn repeat_and_pad_preserve_utf16_units() {
    let src = format!(
        r#"{PRELUDE}
        [
            (HI + "x").repeat(3),
            (HI + LO).repeat(2),
            "x".repeat(0),
            HI.padStart(4, LO),
            "a".padStart(2, PAIR),
            LO.padEnd(4, HI),
            (HI + "x").padEnd(4, PAIR),
        ]
        "#
    );
    let expected = vec![
        vec![0xD83D, 0x78, 0xD83D, 0x78, 0xD83D, 0x78],
        vec![0xD83D, 0xDE00, 0xD83D, 0xDE00],
        vec![],
        vec![0xDE00, 0xDE00, 0xDE00, 0xD83D],
        vec![0xD83D, 0x61],
        vec![0xDE00, 0xD83D, 0xD83D, 0xD83D],
        vec![0xD83D, 0x78, 0xD83D, 0xDE00],
    ];
    for stress_gc in [false, true] {
        assert_eq!(eval_array_units(&src, stress_gc), expected);
    }
}

#[test]
fn split_preserves_lone_surrogates_and_utf16_units() {
    let src = format!(
        r#"{PRELUDE}
        [
            ...PAIR.split(""),
            ...HI.split(""),
            ...("a" + HI + "b").split(""),
            ...(HI + "-" + LO + "-" + PAIR).split("-"),
            ...(HI + "x" + LO).split(HI),
            ..."a,b,c".split(",", 2),
            ...PAIR.split("", 1),
            ..."abc".split(),
            ..."abc".split(undefined),
            ..."abc".split(",", 0),
        ]
        "#
    );
    let expected = vec![
        vec![0xD83D],
        vec![0xDE00],
        vec![0xD83D],
        u("a"),
        vec![0xD83D],
        u("b"),
        vec![0xD83D],
        vec![0xDE00],
        vec![0xD83D, 0xDE00],
        vec![],
        [u("x"), vec![0xDE00]].concat(),
        u("a"),
        u("b"),
        vec![0xD83D],
        u("abc"),
        u("abc"),
    ];
    for stress_gc in [false, true] {
        assert_eq!(eval_array_units(&src, stress_gc), expected);
    }
}

#[test]
fn replace_and_replace_all_string_paths_preserve_surrogates() {
    let src = format!(
        r#"{PRELUDE}
        [
            (HI + "x" + HI).replace(HI, "Y"),
            (HI + "x" + HI).replace(HI, LO),
            (PAIR + "x").replace(PAIR, "$$-$&-$`-$'"),
            (HI + "x").replace(HI, "<$&|$`|$'>"),
            "abc".replace("b", "$`|$'"),
            ("a" + HI + "b").replace(HI, (m, off, str) =>
                "[" + m.charCodeAt(0).toString(16) + "," + off + "," + str.length + "]"),
            ("a" + HI + "b").replace(HI, () => LO),
            (HI + "-" + HI).replaceAll(HI, LO),
            (HI + LO).replaceAll("", "-"),
            (PAIR + "x").replaceAll(LO, "[$&]"),
            (HI + LO).replaceAll(HI, (m, off) => String(off)),
            (HI + LO).replaceAll(HI, (m, off, str) =>
                String(m.charCodeAt(0)) + ":" + off + ":" + str.length),
        ]
        "#
    );
    let expected = vec![
        [u("Y"), u("x"), vec![0xD83D]].concat(),
        [vec![0xDE00], u("x"), vec![0xD83D]].concat(),
        [u("$-"), vec![0xD83D, 0xDE00], u("--xx")].concat(),
        [u("<"), vec![0xD83D], u("||x>x")].concat(),
        u("aa|cc"),
        [u("a[d83d,1,3]b")].concat(),
        [u("a"), vec![0xDE00], u("b")].concat(),
        [vec![0xDE00], u("-"), vec![0xDE00]].concat(),
        [u("-"), vec![0xD83D], u("-"), vec![0xDE00], u("-")].concat(),
        [vec![0xD83D], u("["), vec![0xDE00], u("]x")].concat(),
        [u("0"), vec![0xDE00]].concat(),
        [u("55357:0:2"), vec![0xDE00]].concat(),
    ];
    for stress_gc in [false, true] {
        assert_eq!(eval_array_units(&src, stress_gc), expected);
    }
}

#[test]
fn string_raw_preserves_raw_segments_and_substitutions() {
    let src = format!(
        r#"{PRELUDE}
        [
            String.raw({{ raw: [HI, "x", LO] }}, HI, LO),
            String.raw({{ raw: [PAIR, ""] }}, "!"),
            String.raw({{ raw: [HI, LO] }}),
            String.raw`\uD83D${{HI}}\uDE00`,
        ]
        "#
    );
    let expected = vec![
        [
            vec![0xD83D],
            vec![0xD83D],
            u("x"),
            vec![0xDE00],
            vec![0xDE00],
        ]
        .concat(),
        [vec![0xD83D, 0xDE00], u("!")].concat(),
        vec![0xD83D, 0xDE00],
        [u("\\uD83D"), vec![0xD83D], u("\\uDE00")].concat(),
    ];
    for stress_gc in [false, true] {
        assert_eq!(eval_array_units(&src, stress_gc), expected);
    }
}

#[test]
fn string_iterator_yields_code_points_and_lone_surrogates() {
    let src = format!(
        r#"{PRELUDE}
        function collect(s) {{
            const it = s[Symbol.iterator]();
            const out = [];
            for (;;) {{
                const step = it.next();
                if (step.done) break;
                out.push(step.value);
            }}
            return out;
        }}
        [
            ...collect(PAIR),
            ...collect(HI),
            ...collect(LO),
            ...collect("a" + HI + "b"),
            ...collect("" + PAIR + HI + "x" + LO),
        ]
        "#
    );
    let expected = vec![
        vec![0xD83D, 0xDE00],
        vec![0xD83D],
        vec![0xDE00],
        u("a"),
        vec![0xD83D],
        u("b"),
        vec![0xD83D, 0xDE00],
        vec![0xD83D],
        u("x"),
        vec![0xDE00],
    ];
    for stress_gc in [false, true] {
        assert_eq!(eval_array_units(&src, stress_gc), expected);
    }
}

#[test]
fn to_string_value_of_and_constructor_preserve_lone_surrogates() {
    let src = format!(
        r#"{PRELUDE}
        const S = "a" + HI + LO + "b";
        [S.toString(), S.valueOf(), String(S), "" + S]
        "#
    );
    let expected = vec![
        [u("a"), vec![0xD83D, 0xDE00], u("b")].concat(),
        [u("a"), vec![0xD83D, 0xDE00], u("b")].concat(),
        [u("a"), vec![0xD83D, 0xDE00], u("b")].concat(),
        [u("a"), vec![0xD83D, 0xDE00], u("b")].concat(),
    ];
    for stress_gc in [false, true] {
        assert_eq!(eval_array_units(&src, stress_gc), expected);
    }
}
