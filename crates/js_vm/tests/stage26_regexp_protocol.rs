use js_vm::{BufferHostHooks, Runtime};

fn eval(src: &str, stress_gc: bool) -> String {
    let mut rt = Runtime::new(Box::new(BufferHostHooks::default()));
    rt.set_stress_gc(stress_gc);
    let realm = rt.default_realm();
    let val = rt
        .eval_script(realm, src, false)
        .unwrap_or_else(|e| panic!("eval failed: {} for {src}", rt.format_error(&e)));
    rt.drain_microtasks(realm).expect("microtasks failed");
    rt.format_value(val)
}

fn assert_eval(src: &str, expected: &str) {
    assert_eq!(eval(src, false), expected);
    assert_eq!(eval(src, true), expected);
}

#[test]
fn well_known_regexp_symbols_and_prototype_methods_exist() {
    let src = r#"
        const syms = [Symbol.match, Symbol.replace, Symbol.search, Symbol.split, Symbol.matchAll];
        const methods = syms.map((s) => typeof RegExp.prototype[s]);
        const own = syms.map((s) => Object.getOwnPropertyDescriptor(RegExp.prototype, s) !== undefined);
        [
            new Set(syms).size,
            methods.join(","),
            own.every(Boolean),
            syms.map((s) => s.description).join(","),
        ].join("|");
    "#;
    assert_eval(
        src,
        "5|function,function,function,function,function|true|Symbol.match,Symbol.replace,Symbol.search,Symbol.split,Symbol.matchAll",
    );
}

#[test]
fn symbol_match_and_match_all_behave_per_spec() {
    let src = r#"
        const g = "a1b2".match(/\d/g);
        const none = "abc".match(/\d/);
        const noneGlobal = "abc".match(/\d/g);
        const ng = /a/;
        const direct = RegExp.prototype[Symbol.match].call(ng, "ba");
        const r = /\d/g;
        const directGlobal = RegExp.prototype[Symbol.match].call(r, "a1b2");
        const empty = "ab".match(/(?:)/g);
        const all = [..."a1b22".matchAll(/(?<n>\d+)/g)]
            .map((x) => x.groups.n + "@" + x.index + "@" + x.input)
            .join(",");
        const it = "aa".matchAll(/a/g);
        const iterable = it[Symbol.iterator]() === it;
        const directAll = [...RegExp.prototype[Symbol.matchAll].call(/a/g, "aba")]
            .map((x) => x[0] + x.index)
            .join(",");
        const singleAll = [...RegExp.prototype[Symbol.matchAll].call(/\d+/, "a1b2")].length;
        let nonGlobalThrew = false;
        try { "a".matchAll(/a/); } catch (e) { nonGlobalThrew = e instanceof TypeError; }
        [
            g.join(","),
            none === null,
            noneGlobal === null,
            direct[0] + ":" + direct.index + ":" + direct.input,
            directGlobal.join(","),
            r.lastIndex,
            empty.length,
            all,
            iterable,
            directAll,
            singleAll,
            nonGlobalThrew,
        ].join("|");
    "#;
    assert_eval(
        src,
        "1,2|true|true|a:1:ba|1,2|0|3|1@1@a1b22,22@3@a1b22|true|a0,a2|1|true",
    );
}

#[test]
fn symbol_replace_templates_and_function_replacers() {
    let src = r#"
        const t = [];
        t.push("abc".replace(/b/, "[$&|$`|$'|$$]"));
        t.push("a1b2".replace(/(\d)/g, "($1:$&)"));
        t.push("2024-07".replace(/(?<y>\d{4})-(?<m>\d{2})/, "$<m>/$<y>"));
        t.push("a1b2".replace(/(\d)/g, (m, g, off, str, groups) =>
            m + g + off + str.length + ":" + (groups === undefined)));
        t.push("2024-07".replace(/(?<y>\d{4})-(?<m>\d{2})/,
            function (m, y, mo, off, str, groups) {
                return groups.y + "/" + groups.m + "@" + off + "/" + arguments.length;
            }));
        t.push("abc".replace(/()/g, "-"));
        t.push("a1b2".replaceAll(/\d/g, "X"));
        t.push("a1b2".replace(/(\d)/g, "$1$1"));
        t.push("abcdef".replace(/cd/, "[$&][$`][$'][$$]"));
        t.push("ab".replace(/(?<x>a)/, "<$<y>>"));
        t.push("abc".replace(/b/, "$1-$2-$12-$0"));
        t.push("a1b".replace(/(\d)/, function () { return [...arguments].map(String).join(","); }));
        const r = /a/g;
        t.push("abc".replace(r, "x") + ":" + r.lastIndex);
        const sticky = /a/gy;
        t.push("aba".replace(sticky, "X"));
        t.push(RegExp.prototype[Symbol.replace].call(/b/, "abc", "X"));
        t.join("|");
    "#;
    assert_eval(
        src,
        "a[b|a|c|$]c|a(1:1)b(2:2)|07/2024|a1114:trueb2234:true|2024/07@0/6|-a-b-c-|aXbX|a11b22|ab[cd][ab][ef][$]ef|<>b|a$1-$2-$12-$0c|a1,1,1,a1bb|xbc:0|Xba|aXc",
    );
}

#[test]
fn symbol_search_preserves_last_index() {
    let src = r#"
        const r = /b/g;
        r.lastIndex = 5;
        const found = "abc".search(r);
        const r2 = /x/;
        r2.lastIndex = 7;
        const missing = "abc".search(r2);
        const custom = { [Symbol.search](s) { return s.length + 100; } };
        const customResult = "abc".search(custom);
        const direct = RegExp.prototype[Symbol.search].call(/b/, "abc");
        const empty = "abc".search(/(?:)/);
        [found, r.lastIndex, missing, r2.lastIndex, customResult, direct, empty].join(",");
    "#;
    assert_eval(src, "1,5,-1,7,103,1,0");
}

#[test]
fn symbol_split_handles_limits_captures_zero_length_and_last_index() {
    let src = r#"
        const a = "a1b2".split(/(\d)/);
        const b = "a1b2".split(/(\d)/, 3);
        const c = "ab".split(/(?:)/);
        const d = "".split(/(?:)/);
        const e = "a".split(/x*/);
        const r = /,/g;
        r.lastIndex = 7;
        const f = "a,b".split(r);
        const g = "ba".split(/a/y);
        const h = "aba".split(/a/gy);
        const custom = { [Symbol.split](s, l) { return ["S", s, l]; } };
        const i = "abc".split(custom, 7);
        const direct = RegExp.prototype[Symbol.split].call(/,/, "a,b,c");
        [
            a.join("|"),
            b.join("|"),
            c.join("|"),
            d.length,
            e.join("|"),
            f.join("|") + ":" + r.lastIndex,
            g.join("|"),
            h.join("|"),
            i.join(","),
            direct.join("|"),
        ].join(";");
    "#;
    assert_eval(src, "a|1|b|2|;a|1|b;a|b;0;a;a|b:7;b|;|b|;S,abc,7;a|b|c");
}

#[test]
fn string_methods_dispatch_to_custom_symbol_methods() {
    let src = r#"
        const matchCustom = { [Symbol.match](s) { return "M:" + s; } };
        const replaceCustom = { [Symbol.replace](s, r) { return "R:" + s + ":" + r; } };
        const searchCustom = { [Symbol.search](s) { return s.length + 40; } };
        const splitCustom = { [Symbol.split](s, l) { return ["S", s, l]; } };
        const matchAllCustom = { [Symbol.matchAll](s) { return [s]; } };
        const results = [
            "abc".match(matchCustom),
            "abc".replace(replaceCustom, "x"),
            "abc".replaceAll(replaceCustom, "y"),
            "abc".search(searchCustom),
            "abc".split(splitCustom, 9).join(","),
            [..."abc".matchAll(matchAllCustom)].join(","),
            "abc".match("b")[0],
            "abc".search("b"),
            "abc".replace("b", "X"),
            "a,b".split(",").join("|"),
            "a1b2".match("\\d")[0],
            "abc".matchAll("b") instanceof Object,
        ];
        let nonGlobalReplaceAll = false;
        try { "a".replaceAll(/a/, "b"); } catch (e) { nonGlobalReplaceAll = e instanceof TypeError; }
        results.push(nonGlobalReplaceAll);
        results.join("|");
    "#;
    assert_eval(
        src,
        "M:abc|R:abc:x|R:abc:y|43|S,abc,9|abc|b|1|aXc|a|b|1|true|true",
    );
}

#[test]
fn generic_regexp_like_objects_work_via_exec() {
    let src = r#"
        const rx = {
            global: false,
            exec(s) {
                const a = ["b"];
                a.index = 1;
                a.input = s;
                return a;
            },
        };
        const m = RegExp.prototype[Symbol.match].call(rx, "abc");
        const rep = RegExp.prototype[Symbol.replace].call(rx, "abc", "X");
        const search = RegExp.prototype[Symbol.search].call(rx, "abc");
        const rx2 = {
            global: false,
            exec(s) {
                const a = ["2024", "2024"];
                a.index = 0;
                a.input = s;
                a.groups = { y: "2024" };
                return a;
            },
        };
        const named = RegExp.prototype[Symbol.replace].call(rx2, "2024", "$<y>!");
        [m[0], rep, search, named].join("|");
    "#;
    assert_eval(src, "b|aXc|1|2024!");
}

#[test]
fn unicode_property_escapes_cover_categories_scripts_and_binary_properties() {
    let src = r#"
        const ok = [
            /^\p{L}+$/u.test("héllo"),
            /^\p{Lu}$/u.test("A"),
            /^\p{Ll}$/u.test("a"),
            /^\p{Lt}$/u.test("ǅ"),
            /^\p{LC}$/u.test("A"),
            /^\p{Mn}$/u.test("\u0301"),
            /^\p{Nd}$/u.test("٣"),
            /^\p{Nl}$/u.test("Ⅳ"),
            /^\p{No}$/u.test("²"),
            /^\p{P}$/u.test("!"),
            /^\p{S}$/u.test("+"),
            /^\p{Zs}$/u.test(" "),
            /^\p{Cc}$/u.test("\n"),
            /^\p{Cn}$/u.test("\u0378"),
            /^\p{General_Category=Letter}$/u.test("é"),
            /^\p{gc=Lu}$/u.test("A"),
            /^\p{Script=Latin}$/u.test("a"),
            /^\p{sc=Greek}$/u.test("α"),
            /^\p{Script=Cyrillic}$/u.test("Ж"),
            /^\p{Script=Han}$/u.test("漢"),
            /^\p{Script_Extensions=Hira}$/u.test("ー"),
            /^\p{scx=Latn}$/u.test("a"),
            /^\p{ASCII}+$/u.test("abc"),
            /^\p{ASCII_Hex_Digit}$/u.test("F"),
            /^\p{Alphabetic}$/u.test("é"),
            /^\p{Any}$/u.test("😀"),
            /^\p{Assigned}$/u.test("a"),
            /^\p{Case_Ignorable}$/u.test("\u0301"),
            /^\p{Cased}$/u.test("A"),
            /^\p{Changes_When_Uppercased}$/u.test("a"),
            /^\p{Changes_When_Lowercased}$/u.test("A"),
            /^\p{Dash}$/u.test("-"),
            /^\p{Default_Ignorable_Code_Point}$/u.test("\u200B"),
            /^\p{Deprecated}$/u.test("\u0149"),
            /^\p{Diacritic}$/u.test("^"),
            /^\p{Emoji}$/u.test("😀"),
            /^\p{Emoji_Presentation}$/u.test("😀"),
            /^\p{Extended_Pictographic}$/u.test("😀"),
            /^\p{Hex_Digit}$/u.test("F"),
            /^\p{ID_Start}$/u.test("x"),
            /^\p{ID_Continue}$/u.test("1"),
            /^\p{Ideographic}$/u.test("漢"),
            /^\p{Join_Control}$/u.test("\u200D"),
            /^\p{Lowercase}$/u.test("a"),
            /^\p{Math}$/u.test("+"),
            /^\p{Noncharacter_Code_Point}$/u.test("\uFFFF"),
            /^\p{Pattern_Syntax}$/u.test("!"),
            /^\p{Pattern_White_Space}$/u.test("\n"),
            /^\p{Quotation_Mark}$/u.test("\""),
            /^\p{Radical}$/u.test("⺀"),
            /^\p{Regional_Indicator}$/u.test("\u{1F1E6}"),
            /^\p{Sentence_Terminal}$/u.test("."),
            /^\p{Soft_Dotted}$/u.test("i"),
            /^\p{Terminal_Punctuation}$/u.test(","),
            /^\p{Unified_Ideograph}$/u.test("漢"),
            /^\p{Uppercase}$/u.test("A"),
            /^\p{Variation_Selector}$/u.test("\uFE0F"),
            /^\p{White_Space}$/u.test("\t"),
            /^\p{XID_Start}$/u.test("x"),
            /^\p{XID_Continue}$/u.test("1"),
            /\P{L}/u.test("1"),
            /[^\p{L}]/u.test("1"),
            /^[\p{L}\p{N}]+$/u.test("a1é"),
            /^\p{AHex}$/u.test("A"),
            /^\p{WSpace}$/u.test(" "),
            /\p{L}/.test("p{L}"),
        ];
        const invalid = [
            ["\\p{Unknown}", "u"],
            ["\\p{Latin}", "u"],
            ["\\p{General_Category=Unknown}", "u"],
            ["\\p{Script=NotAScript}", "u"],
            ["\\p{NotAProperty}", "u"],
            ["\\p{Lu", "u"],
            ["\\p{}", "u"],
        ].map(([p, f]) => {
            try { new RegExp(p, f); return false; }
            catch (e) { return e.name === "SyntaxError"; }
        });
        [ok.every(Boolean), invalid.every(Boolean)].join("|");
    "#;
    assert_eval(src, "true|true");
}

#[test]
fn v_mode_set_operations_nested_classes_and_string_disjunctions() {
    let src = r#"
        const ok = [
            /[a--b]/v.test("a") && !/[a--b]/v.test("b"),
            !/[a&&b]/v.test("a"),
            /[[a]]/v.test("a") && !/[[a]]/v.test("b"),
            /^[[a-z]&&[^aeiou]]+$/v.test("bcd"),
            !/^[[a-z]&&[^aeiou]]+$/v.test("abc"),
            /^[\p{L}--[a-z]]+$/v.test("É"),
            !/^[\p{L}--[a-z]]+$/v.test("a"),
            /^[[a-z]--[aeiou]]+$/v.test("bcd"),
            /^[\q{abc|de}]$/v.test("abc"),
            /^[\q{abc|de}]$/v.test("de"),
            !/^[\q{abc|de}]$/v.test("ab"),
            /^[\q{abc|de}x]+$/v.test("abcxde"),
            /^[[\q{ab}]c]$/v.test("ab"),
            /^\p{Letter}+$/v.test("é"),
            /\P{L}/v.test("1"),
            /[^\p{L}]/v.test("1"),
            /^[\q{ab|cd}]$/iv.test("AB"),
            /^[\p{ASCII}--[0-9]]+$/v.test("abc"),
            /^[[a-z]--[b-d]]+$/v.test("aexyz"),
            /^[\q{ab}--\q{a}]$/v.test("ab"),
            !/^[\q{ab}--\q{a}]$/v.test("a"),
            /^[\q{ab}&&\q{ab}]$/v.test("ab"),
            !/^[\q{ab}&&\q{ab}]$/v.test("a"),
            /^[[a-z]--\q{a}]$/v.test("b"),
            !/^[[a-z]--\q{a}]$/v.test("a"),
        ];
        const invalid = [
            ["[a-z&&b]", "v"],
            ["[a-z--b]", "v"],
            ["[a-z--[aeiou]]", "v"],
            ["[a-z--\\q{a}]", "v"],
            ["\\q{ab}", "v"],
            ["[\\q{ab]", "v"],
            ["[a&&]", "v"],
            ["[a--]", "v"],
            ["[[a]", "v"],
            ["[a&&b--c]", "v"],
            ["[^\\q{ab}]", "v"],
            ["[!!]", "v"],
            ["[$$]", "v"],
            ["[**]", "v"],
            ["[~~]", "v"],
        ].map(([p, f]) => {
            try { new RegExp(p, f); return false; }
            catch (e) { return e.name === "SyntaxError"; }
        });
        [ok.every(Boolean), invalid.every(Boolean)].join("|");
    "#;
    assert_eval(src, "true|true");
}

#[test]
fn v_mode_string_disjunction_case_folding_in_set_operations() {
    let src = r#"
        const ok = [
            /^[\q{ab}--\q{AB}]$/v.test("ab"),
            !/^[\q{ab}--\q{AB}]$/v.test("AB"),
            !/^[\q{ab}--\q{AB}]$/iv.test("ab"),
            !/^[\q{ab}--\q{AB}]$/iv.test("AB"),
            !/^[\q{ab}&&\q{AB}]$/v.test("ab"),
            /^[\q{ab}&&\q{AB}]$/iv.test("ab"),
            /^[\q{ab}&&\q{AB}]$/iv.test("AB"),
            /^[\q{ab|cd}&&\q{AB|CD}]$/iv.test("ab"),
            /^[\q{ab|cd}--\q{AB}]$/iv.test("cd"),
            !/^[\q{ab|cd}--\q{AB}]$/iv.test("ab"),
            /^[\q{Ab|cd}]$/iv.test("aB"),
            /^[\q{Ab|cd}]$/v.test("Ab"),
            !/^[\q{Ab|cd}]$/v.test("aB"),
            /^[\q{αβ}&&\q{ΑΒ}]$/iv.test("αβ"),
            /^[\q{αβ}--\q{ΑΒ}]$/iv.test("αβ") === false,
            /^[[a-z]&&\q{A}]$/iv.test("a"),
            /^[[a-z]&&\q{A}]$/iv.test("A"),
            !/^[[a-z]--\q{A}]$/iv.test("a"),
            !/^[[a-z]--\q{A}]$/iv.test("A"),
            /^[[a-z]--\q{A}]$/iv.test("b"),
            /[!]/v.test("!"),
        ];
        [ok.every(Boolean)].join("|");
    "#;
    assert_eval(src, "true");
}

#[test]
fn bidi_mirrored_property_escape_works() {
    let src = r#"
        const ok = [
            /^\p{Bidi_Mirrored}$/u.test("("),
            /^\p{Bidi_Mirrored}$/u.test(")"),
            /^\p{Bidi_Mirrored}$/u.test("["),
            /^\p{Bidi_Mirrored}$/u.test("]"),
            /^\p{Bidi_Mirrored}$/u.test("<"),
            /^\p{Bidi_Mirrored}$/u.test("«"),
            /^\p{Bidi_Mirrored}$/u.test("∑"),
            /^\p{Bidi_Mirrored}$/u.test("{"),
            /^\p{Bidi_M}$/u.test("}"),
            /^\p{Bidi_Mirrored}$/v.test("("),
            !/^\p{Bidi_Mirrored}$/u.test("a"),
            !/^\p{Bidi_Mirrored}$/u.test("1"),
            !/^\p{Bidi_Mirrored}$/u.test("±"),
            /\P{Bidi_Mirrored}/u.test("a"),
            !/\P{Bidi_Mirrored}/u.test("("),
            /^[\p{Bidi_Mirrored}]+$/u.test("()[]{}"),
            /^[^\p{Bidi_Mirrored}]+$/u.test("abc"),
            !/^\p{Bidi_Mirrored}$/v.test("a"),
        ];
        const invalid = [
            ["\\p{Bidi_Mirrored_Unknown}", "u"],
        ].map(([p, f]) => {
            try { new RegExp(p, f); return false; }
            catch (e) { return e.name === "SyntaxError"; }
        });
        [ok.every(Boolean), invalid.every(Boolean)].join("|");
    "#;
    assert_eval(src, "true|true");
}

#[test]
fn regexp_subclass_and_species_split_behave_per_spec() {
    let src = r#"
        class R extends RegExp {}
        const r = new R("a", "g");
        const expr = new (class extends RegExp {})("a", "i");
        const base = [
            Object.getPrototypeOf(r) === R.prototype,
            r instanceof R,
            r instanceof RegExp,
            r.source === "a",
            r.flags === "g",
            r.global === true,
            r.exec("a")[0] === "a",
            (r.lastIndex = 0, r.test("a") === true),
            r[Symbol.match]("a1a")[0] === "a",
            RegExp.prototype.exec.call(r, "a")[0] === "a",
            (r.lastIndex = 0, r.exec("a")[0] === "a"),
            Object.getPrototypeOf(R) === RegExp,
            Object.getPrototypeOf(R.prototype) === RegExp.prototype,
            r.constructor === R,
            RegExp[Symbol.species] === RegExp,
            R[Symbol.species] === R,
            Object.getOwnPropertyDescriptor(RegExp, Symbol.species).configurable === true,
            typeof Object.getOwnPropertyDescriptor(RegExp, Symbol.species).get === "function",
            expr.source === "a",
            expr.flags === "i",
            expr.ignoreCase === true,
            expr.test("A") === true,
            expr instanceof RegExp,
        ];
        let seen = null;
        class S extends RegExp {
            static get [Symbol.species]() {
                return function (pattern, flags) {
                    seen = [pattern === sp, flags];
                    return new RegExp(pattern, flags);
                };
            }
        }
        const sp = new S(",");
        const splitOut = "a,b,c".split(sp);
        let seen2 = null;
        class S2 extends RegExp {
            static get [Symbol.species]() {
                return function (pattern, flags) {
                    seen2 = flags;
                    return new RegExp(pattern, flags);
                };
            }
        }
        const sp2 = new S2(",", "g");
        const out2 = "a,b".split(sp2);
        let calls = 0;
        class S3 extends RegExp {
            static get [Symbol.species]() {
                calls++;
                return RegExp;
            }
        }
        const sp3 = new S3(",");
        const limit0 = "a,b".split(sp3, 0);
        let customFlags = null;
        class S4 extends RegExp {
            static get [Symbol.species]() {
                return function (pattern, flags) {
                    customFlags = flags;
                    return {
                        lastIndex: 0,
                        exec(s) {
                            const i = this.lastIndex;
                            if (s[i] !== ",") return null;
                            const a = [","];
                            a.index = i;
                            a.input = s;
                            return a;
                        },
                    };
                };
            }
        }
        const sp4 = new S4(",");
        const out4 = "a,b".split(sp4);
        const direct = RegExp.prototype[Symbol.split].call(sp, "x,y,z");
        let badSpecies = false;
        try {
            const bad = /,/;
            bad.constructor = { [Symbol.species]: 123 };
            "a,b".split(bad);
        } catch (e) {
            badSpecies = e instanceof TypeError;
        }
        const speciesResults = [
            splitOut.join("|") === "a|b|c",
            seen[0],
            seen[1] === "y",
            sp.lastIndex === 0,
            out2.join("|") === "a|b",
            seen2 === "gy",
            sp2.lastIndex === 0,
            limit0.length === 0,
            calls === 1,
            out4.join("|") === "a|b",
            customFlags === "y",
            direct.join("|") === "x|y|z",
            badSpecies,
        ];
        [base.every(Boolean), speciesResults.every(Boolean)].join("|");
    "#;
    assert_eval(src, "true|true");
}
