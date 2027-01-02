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

#[test]
fn array_join_preserves_utf16_holes_nested_and_cycles() {
    let src = r#"
        const HI = "\uD801";
        const LO = "\uDC00";
        const obj = { toString() { return "o" + HI; } };
        const sepObj = { toString() { return LO + "|"; } };
        const cyc = [];
        cyc.push(cyc);
        const cyc2 = [];
        cyc2.push("x", cyc2, "y");
        const cyc3 = [];
        cyc3.push(cyc3, 1);
        const m1 = [];
        const m2 = [];
        m1.push(m2);
        m2.push(m1);
        const sepCyc = [1];
        sepCyc.push(sepCyc);
        const nested = [2, HI, [LO]];
        const mixed = [1, , null, undefined, "a" + HI, obj, nested, []];
        [
            [HI, LO, "x"].join("|"),
            ["a" + HI, "b" + LO].join(HI),
            ["a" + HI, "b" + LO].join(sepObj),
            mixed.join("|"),
            [1, , null, undefined].join("|"),
            [1, , null, undefined].join(),
            [].join("|"),
            [,,].join("-"),
            cyc.join("-"),
            cyc.join(),
            cyc2.join("-"),
            cyc3.join(","),
            m1.join("-"),
            sepCyc.join(sepCyc),
            [HI, LO].toLocaleString(),
            cyc.toString(),
            Array.prototype.join.call({ 0: HI, 1: LO, length: 2 }, "|"),
        ].map((x) => String(x))
    "#;

    let hi = [0xD801u16];
    let lo = [0xDC00u16];
    let mut mixed = u("1||||a");
    mixed.extend_from_slice(&hi);
    mixed.extend_from_slice(&u("|o"));
    mixed.extend_from_slice(&hi);
    mixed.extend_from_slice(&u("|2,"));
    mixed.extend_from_slice(&hi);
    mixed.push(u16::from(b','));
    mixed.extend_from_slice(&lo);
    mixed.push(u16::from(b'|'));

    let expected: Vec<Vec<u16>> = vec![
        vec![0xD801, 0x7C, 0xDC00, 0x7C, 0x78],
        vec![0x61, 0xD801, 0xD801, 0x62, 0xDC00],
        vec![0x61, 0xD801, 0xDC00, 0x7C, 0x62, 0xDC00],
        mixed,
        u("1|||"),
        u("1,,,"),
        Vec::new(),
        u("-"),
        Vec::new(),
        Vec::new(),
        u("x--y"),
        u(",1"),
        Vec::new(),
        u("11,"),
        vec![0xD801, 0x2C, 0xDC00],
        Vec::new(),
        vec![0xD801, 0x7C, 0xDC00],
    ];
    for stress_gc in [false, true] {
        assert_eq!(eval_array_units(src, stress_gc), expected);
    }
}

#[test]
fn regexp_source_preserves_constructor_surrogates_and_escapes() {
    let src = r#"
        const HI = "\uD801";
        const LO = "\uDC00";
        const PAIR = "\uD801\uDC00";
        const rLone = new RegExp(HI);
        const rLow = new RegExp(LO);
        const rPair = new RegExp(PAIR);
        const rEsc = new RegExp("\\uD801");
        const rEscN = new RegExp("\\n");
        const rSlash = new RegExp("a/b");
        const rEscSlash = new RegExp("a\\/b");
        const rDoubleBs = new RegExp("a\\\\/b");
        const rClassSlash = new RegExp("[/]");
        const rNl = new RegExp("\n");
        const rCr = new RegExp("\r");
        const rLs = new RegExp("\u2028");
        const rPs = new RegExp("\u2029");
        const rEmpty = new RegExp("");
        const rFrom = new RegExp(rLone);
        const rFromSlash = new RegExp(rSlash);
        const rFromFlags = new RegExp(rLone, "gi");
        const compiled = new RegExp("x");
        compiled.compile("a/b");
        const compiledLone = new RegExp("x");
        compiledLone.compile(HI);
        const desc = Object.getOwnPropertyDescriptor(rSlash, "source");
        [
            rLone.source,
            rLow.source,
            rPair.source,
            rEsc.source,
            rEscN.source,
            rSlash.source,
            rEscSlash.source,
            rDoubleBs.source,
            rClassSlash.source,
            rNl.source,
            rCr.source,
            rLs.source,
            rPs.source,
            rEmpty.source,
            rFrom.source,
            rFromSlash.source,
            rFromFlags.source,
            rFromFlags.flags,
            compiled.source,
            compiledLone.source,
            /[\uD801]/.source,
            /a\/b/.source,
            /\n/.source,
            rLone.toString(),
            rSlash.toString(),
            rEmpty.toString(),
            desc.value,
            String(desc.writable),
            String(desc.enumerable),
            String(desc.configurable),
            rSlash.flags,
            String(rSlash.global),
            String(rSlash.ignoreCase),
            String(rLone.test(HI)),
            String(rLone.exec(HI)[0].charCodeAt(0)),
            String(rLow.test(LO)),
            String(rPair.test(PAIR)),
            String(rEsc.test(HI)),
            String(rEscN.test("\n")),
            String(new RegExp(rLone, "gi").test(HI)),
            String(new RegExp(rLone, "gi").global),
        ].map((x) => String(x))
    "#;

    let hi = vec![0xD801u16];
    let lo = vec![0xDC00u16];
    let mut slash_to_string = vec![u16::from(b'/')];
    slash_to_string.extend_from_slice(&u("a\\/b"));
    slash_to_string.push(u16::from(b'/'));
    let mut lone_to_string = vec![u16::from(b'/'), 0xD801];
    lone_to_string.push(u16::from(b'/'));

    let expected: Vec<Vec<u16>> = vec![
        hi.clone(),
        lo.clone(),
        vec![0xD801, 0xDC00],
        u("\\uD801"),
        u("\\n"),
        u("a\\/b"),
        u("a\\/b"),
        u("a\\\\\\/b"),
        u("[\\/]"),
        u("\\n"),
        u("\\r"),
        u("\\u2028"),
        u("\\u2029"),
        u("(?:)"),
        hi.clone(),
        u("a\\/b"),
        hi.clone(),
        u("gi"),
        u("a\\/b"),
        hi.clone(),
        u("[\\uD801]"),
        u("a\\/b"),
        u("\\n"),
        lone_to_string,
        slash_to_string,
        u("/(?:)/"),
        u("a\\/b"),
        u("true"),
        u("true"),
        u("true"),
        Vec::new(),
        u("false"),
        u("false"),
        u("true"),
        u("55297"),
        u("true"),
        u("true"),
        u("true"),
        u("true"),
        u("true"),
        u("true"),
    ];
    for stress_gc in [false, true] {
        assert_eq!(eval_array_units(src, stress_gc), expected);
    }
}
