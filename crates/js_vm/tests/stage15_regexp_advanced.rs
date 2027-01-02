use std::time::Instant;

use js_vm::{BufferHostHooks, Runtime};

fn eval(src: &str, stress_gc: bool) -> String {
    let mut rt = Runtime::new(Box::new(BufferHostHooks::default()));
    rt.set_stress_gc(stress_gc);
    let realm = rt.default_realm();
    let val = rt.eval_script(realm, src, false).expect("eval failed");
    rt.drain_microtasks(realm).expect("microtasks failed");
    rt.format_value(val)
}

#[test]
fn lookbehind_positive_negative_and_captures() {
    let src = r#"
        const results = [
            /(?<=foo)bar/.exec("foobar")[0],
            /(?<=foo)bar/.exec("foobar").index,
            /(?<=a)b/.test("b"),
            /(?<=a+)b/.exec("aaab")[0],
            /(?<=a|ab)c/.test("abc"),
            /(?<=(a+))b/.exec("aaab")[1],
            /(?<!foo)bar/.test("bazbar"),
            /(?<!foo)bar/.test("foobar"),
            /(?<!(a))b/.exec("cb")[0],
            /(?<!(a))b/.exec("cb")[1] === undefined,
            /(?<!(a))b/.test("ab"),
            /(?<=(a)\1)b/.exec("aab")[0],
            "a1b2".replace(/(?<=[a-z])\d/g, '#'),
            /(?<=(?<x>a))b/.exec("ab").groups.x,
            /(?<=a(?=b))b/.test("ab"),
        ];
        results.join("|");
    "#;
    assert_eq!(
        eval(src, false),
        "bar|3|false|b|true|aaa|true|false|b|true|false|b|a#b#|a|true"
    );
    assert_eq!(
        eval(src, true),
        "bar|3|false|b|true|aaa|true|false|b|true|false|b|a#b#|a|true"
    );
}

#[test]
fn backreferences_numeric_named_and_ignore_case() {
    let src = r#"
        function throwsSyntax(pattern, flags) {
            try { new RegExp(pattern, flags); return false; }
            catch (e) { return e.name === "SyntaxError"; }
        }
        const results = [
            /(\w+)\s+\1/.exec("hi hi")[0],
            /([a-z]+)\1/i.test("Abab"),
            /(a)(b)\1\2/.exec("abab")[0],
            /(a)(b)\1\2/.exec("abab")[1],
            /(a)(b)\1\2/.exec("abab")[2],
            /(a)(b)(c)(d)(e)(f)(g)(h)(i)(j)\10/.exec("abcdefghijj")[10],
            /(?<word>\w+)\s+\k<word>/.exec("hello hello").groups.word,
            /(?<w>[a-z]+)-\k<w>/i.exec("Foo-fOO")[0],
            /(a)?\1/.test(""),
            /(a)?\1/.test("aa"),
            /(?:(a)|b)\1/.test("bb"),
            /(?<=(a)\1)b/.exec("aab")[1],
            throwsSyntax("(a)\\2"),
            throwsSyntax("\\k<missing>"),
        ];
        results.join("|");
    "#;
    assert_eq!(
        eval(src, false),
        "hi hi|true|abab|a|b|j|hello|Foo-fOO|false|true|false|a|true|true"
    );
    assert_eq!(
        eval(src, true),
        "hi hi|true|abab|a|b|j|hello|Foo-fOO|false|true|false|a|true|true"
    );
}

#[test]
fn named_groups_and_string_method_integration() {
    let src = r#"
        function throwsSyntax(pattern, flags) {
            try { new RegExp(pattern, flags); return false; }
            catch (e) { return e.name === "SyntaxError"; }
        }
        const m = /(?<year>\d{4})-(?<month>\d{2})(?<day>-\d{2})?/.exec("2024-07");
        const groupsOk =
            m.groups.year === "2024" &&
            m.groups.month === "07" &&
            m.groups.day === undefined &&
            "day" in m.groups &&
            Object.getPrototypeOf(m.groups) === null;
        let callbackGroup = "";
        const replaced = "2024-07".replace(
            /(?<y>\d{4})-(?<m>\d{2})/,
            function(match, y, mo, off, str, groups) {
                callbackGroup = groups.y + "/" + groups.m + "@" + off;
                return mo + "/" + y;
            }
        );
        const replacedAll = "2024-01 2025-02".replaceAll(
            /(?<y>\d{4})-(?<m>\d{2})/g,
            "$<m>/$<y>"
        );
        const all = [..."a1b22".matchAll(/(?<n>\d+)/g)]
            .map((x) => x.groups.n + "@" + x.index)
            .join(",");
        const split = "a1b2".split(/(\d)/).join("|");
        const searched = "xx2024-07".search(/(?<=\d{4})-\d{2}/);
        const matchGroup = "id-42".match(/(?<kind>[a-z]+)-(?<num>\d+)/).groups.num;
        const results = [
            groupsOk,
            replaced,
            callbackGroup,
            replacedAll,
            all,
            split,
            searched,
            matchGroup,
            throwsSyntax("(?<x>a)(?<x>b)"),
            throwsSyntax("(?<1a>a)"),
            throwsSyntax("(?<a-b>a)"),
            throwsSyntax("(?<>a)"),
        ];
        results.join("|");
    "#;
    let expected =
        "true|07/2024|2024/07@0|01/2024 02/2025|1@1,22@3|a|1|b|2||6|42|true|true|true|true";
    assert_eq!(eval(src, false), expected);
    assert_eq!(eval(src, true), expected);
}

#[test]
fn indices_flag_and_regexp_flag_properties() {
    let src = r#"
        function throwsSyntax(pattern, flags) {
            try { new RegExp(pattern, flags); return false; }
            catch (e) { return e.name === "SyntaxError"; }
        }
        const m = /(?<x>a)(?<y>b)?/d.exec("a");
        const idxOk =
            m.indices[0][0] === 0 &&
            m.indices[0][1] === 1 &&
            m.indices[1][0] === 0 &&
            m.indices[1][1] === 1 &&
            m.indices[2] === undefined &&
            m.indices.groups.x[0] === 0 &&
            m.indices.groups.x[1] === 1 &&
            m.indices.groups.y === undefined;
        const emoji = /(😀)/d.exec("x😀y");
        const emojiOk =
            emoji.index === 1 &&
            emoji.indices[1][0] === 1 &&
            emoji.indices[1][1] === 3 &&
            emoji[1].length === 2;
        const all = [..."a1b22".matchAll(/(?<n>\d+)/gd)]
            .map((x) => x.indices[1].join(",") + ":" + x.indices.groups.n[1])
            .join("/");
        const r = /x/dgimsuy;
        const ownOk =
            r.source === "x" &&
            r.flags === "dgimsuy" &&
            r.global &&
            r.ignoreCase &&
            r.multiline &&
            r.dotAll &&
            r.sticky &&
            r.unicode &&
            !r.unicodeSets &&
            r.hasIndices &&
            r.lastIndex === 0;
        const descOk =
            Object.getOwnPropertyDescriptor(r, "dotAll").value === true &&
            Object.getOwnPropertyDescriptor(r, "unicode").value === true &&
            Object.getOwnPropertyDescriptor(r, "hasIndices").value === true;
        const v = new RegExp("a", "v");
        const vOk = v.unicodeSets === true && v.unicode === false && v.flags === "v";
        const copied = new RegExp(/ab/gi);
        const copyOk = copied.source === "ab" && copied.flags === "gi";
        const empty = new RegExp("");
        const emptyOk = empty.source === "(?:)" && empty.toString() === "/(?:)/";
        const c = /abc/g;
        c.lastIndex = 2;
        c.compile("b", "iy");
        const compileOk =
            c.source === "b" &&
            c.flags === "iy" &&
            c.sticky === true &&
            c.ignoreCase === true &&
            c.lastIndex === 0 &&
            c.test("B") &&
            c.lastIndex === 1;
        const gre = /(😀)/gu;
        const gm = gre.exec("x😀y");
        const globalOk = gm !== null && gre.lastIndex === 3;
        const errOk =
            throwsSyntax("a", "gg") &&
            throwsSyntax("a", "uv") &&
            throwsSyntax("a", "z") &&
            throwsSyntax("a", "dd");
        const results = [
            idxOk, emojiOk, all, ownOk, descOk, vOk, copyOk, emptyOk,
            compileOk, globalOk, errOk,
        ];
        results.join("|");
    "#;
    let expected = "true|true|1,2:2/3,5:5|true|true|true|true|true|true|true|true";
    assert_eq!(eval(src, false), expected);
    assert_eq!(eval(src, true), expected);
}

#[test]
fn unicode_property_escapes_and_unicode_sets_behavior() {
    let src = r#"
        function throwsSyntax(pattern, flags) {
            try { new RegExp(pattern, flags); return false; }
            catch (e) { return e.name === "SyntaxError"; }
        }
        const checks = [
            /^.$/u.test("😀"),
            /\u{1F600}/u.test("😀"),
            /\uD83D\uDE00/u.test("😀"),
            /[\u{1F600}-\u{1F64F}]/u.test("😀"),
            /^\p{L}+$/u.test("héllo"),
            /\p{Number}/u.test("٣"),
            /\p{Nd}/u.test("٣"),
            /^\p{ASCII}+$/u.test("abc"),
            /\p{White_Space}/u.test("\t"),
            /^\p{Script=Latin}+$/u.test("abc"),
            /^\p{sc=Greek}+$/u.test("αβγ"),
            /^\p{Script=Cyrillic}+$/u.test("Ж"),
            /\P{L}/u.test("1"),
            /[^\p{L}]/u.test("1"),
            /\p{L}/.test("p{L}"),
            /[a-z]/iu.test("A"),
            /\p{Lu}/u.test("A"),
            /a/v.test("a"),
            new RegExp("a", "v").unicodeSets === true,
            /^\p{Letter}+$/v.test("é"),
            /\P{L}/v.test("1"),
            throwsSyntax("\\p{Unknown}", "u"),
            /[a--b]/v.test("a") && !/[a--b]/v.test("b"),
            !/[a&&b]/v.test("a"),
            /[[a]]/v.test("a"),
            /^[\q{ab}]$/v.test("ab"),
            throwsSyntax("[a-z&&b]", "v"),
            throwsSyntax("\\q{ab}", "v"),
            throwsSyntax("a", "uv"),
            throwsSyntax("\\u{110000}", "u"),
        ];
        checks.every(Boolean);
    "#;
    assert_eq!(eval(src, false), "true");
    assert_eq!(eval(src, true), "true");
}

#[test]
fn redos_resistance_and_backtracking_step_limit() {
    let mut rt = Runtime::new(Box::new(BufferHostHooks::default()));
    let realm = rt.default_realm();
    let start = Instant::now();
    let src = r#"
        const normal = /(a+)+b/.test("a".repeat(30) + "c");
        const longLinear = /(a+)+b/.test("a".repeat(2000) + "c");
        const found = /ab/.exec("x".repeat(50000) + "ab");
        let stepErr = "";
        try { /(?<=a)(a+)+b/.test("a".repeat(30) + "c"); }
        catch (e) { stepErr = e.name; }
        let backrefErr = "";
        try { /(a+)+b\1/.test("a".repeat(40) + "c"); }
        catch (e) { backrefErr = e.name; }
        normal + "|" + longLinear + "|" + found.index + "|" + stepErr + "|" + backrefErr;
    "#;
    let val = rt.eval_script(realm, src, false).expect("eval failed");
    assert_eq!(
        rt.format_value(val),
        "false|false|50000|RangeError|RangeError"
    );
    let elapsed = start.elapsed();
    assert!(
        elapsed.as_millis() < 2000,
        "regex execution took too long: {elapsed:?}"
    );
}

#[test]
fn regexp_advanced_features_survive_stress_gc() {
    let src = r#"
        const m = /(?<word>[a-z]+)-(?<num>\d+)/d.exec("abc-42");
        const r = "x1y22".replace(
            /(?<d>\d+)/g,
            (match, p, off, s, g) => "<" + g.d + ">"
        );
        const a = [..."a1b2".matchAll(/(?<n>\d)/gd)]
            .map((x) => x.groups.n + ":" + x.indices[1][0] + ":" + x.indices.groups.n[1])
            .join(",");
        const lb = /(?<=(a+))b/.exec("aaab")[1];
        [
            m.groups.word,
            m.groups.num,
            m.indices.groups.num.join("-"),
            r,
            a,
            lb,
            /(\w+)\1/.test("abab"),
        ].join("|");
    "#;
    let expected = "abc|42|4-6|x<1>y<22>|1:1:2,2:3:4|aaa|true";
    assert_eq!(eval(src, false), expected);
    assert_eq!(eval(src, true), expected);
}
