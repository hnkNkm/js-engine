/*---
description: Unicode property escapes for categories, scripts, binary properties, and Bidi_Mirrored
---*/
assert.sameValue(/^\p{L}+$/u.test("abcπ变量"), true);
assert.sameValue(/^\p{Script=Greek}+$/u.test("αβγ"), true);
assert.sameValue(/^\p{Script=Greek}+$/u.test("abc"), false);
assert.sameValue(/^\p{Script_Extensions=Latin}+$/u.test("abc"), true);
assert.sameValue(/^\p{General_Category=Decimal_Number}+$/u.test("123"), true);
assert.sameValue(/^\p{ASCII}+$/u.test("abc"), true);
assert.sameValue(/^\p{Alphabetic}+$/u.test("abc"), true);
assert.sameValue(/^\p{Bidi_Mirrored}+$/u.test("()[]{}<>«∑"), true);
assert.sameValue(/^\p{Bidi_Mirrored}+$/u.test("a1±"), false);
assert.sameValue(/^\P{Bidi_Mirrored}+$/u.test("a1±"), true);
assert.sameValue(/^\p{Bidi_M}+$/u.test("()"), true);
assert.throws(SyntaxError, () => new RegExp("\\p{Not_A_Property}", "u"));
assert.throws(SyntaxError, () => new RegExp("\\p{L", "u"));
assert.throws(SyntaxError, () => new RegExp("\\p{Not_A_Property}", "v"));
