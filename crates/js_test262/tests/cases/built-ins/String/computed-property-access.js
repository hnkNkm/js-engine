/*---
description: Computed property access on String primitives resolves length, indices, out-of-range keys, methods, and lone surrogates
---*/
const s = "abc";
assert.sameValue(s["length"], 3);
assert.sameValue(s["length"], s.length);
assert.sameValue(s[0], "a");
assert.sameValue(s["0"], "a");
assert.sameValue(s[2], "c");
assert.sameValue(s["2"], s.charAt(2));
assert.sameValue(s[3], undefined);
assert.sameValue(s["3"], undefined);
assert.sameValue(s[-1], undefined);
assert.sameValue(s[1.5], undefined);
assert.sameValue(s[true], undefined);
assert.sameValue(s["01"], undefined);
assert.sameValue(s["missing"], undefined);

assert.sameValue(s["toUpperCase"](), "ABC");
assert.sameValue(s["toUpperCase"](), s.toUpperCase());
assert.sameValue(s["slice"](1), "bc");
assert.sameValue(s["charAt"](2), "c");
assert.sameValue(s["charCodeAt"](0), 97);
assert.sameValue(s["indexOf"]("b"), 1);
assert.sameValue(s["includes"]("bc"), true);
assert.sameValue(s["startsWith"]("ab"), true);
assert.sameValue(s["endsWith"]("bc"), true);
assert.sameValue(s["at"](-1), "c");
assert.sameValue(s["constructor"], String);
assert.sameValue(s["constructor"], s.constructor);

// Methods extracted from computed access still require a valid string receiver.
assert.sameValue(String.prototype["slice"].call(s, 1), "bc");
assert.sameValue(s["slice"].call(s, 2), "c");
assert.throws(TypeError, () => String.prototype["slice"].call(null, 0));
assert.throws(TypeError, () => String.prototype["charAt"].call(undefined, 0));

assert.sameValue(""[0], undefined);
assert.sameValue(""["length"], 0);
assert.sameValue(""["toUpperCase"](), "");

// Lone surrogates are indexed as individual UTF-16 code units.
const HI = "\uD801";
const LO = "\uDC00";
const sur = "a" + HI + "b" + LO;
assert.sameValue(sur["length"], 4);
assert.sameValue(sur[0], "a");
assert.sameValue(sur[1], HI);
assert.sameValue(sur["1"], HI);
assert.sameValue(sur[2], "b");
assert.sameValue(sur[3], LO);
assert.sameValue(sur["3"], LO);
assert.sameValue(sur[4], undefined);
assert.sameValue(sur["4"], undefined);
assert.sameValue(sur[1].charCodeAt(0), 0xD801);
assert.sameValue(sur[3].charCodeAt(0), 0xDC00);
assert.sameValue(sur.charCodeAt(1), 0xD801);
assert.sameValue(sur["charAt"](1), HI);
assert.sameValue(sur["slice"](1, 2), HI);
assert.sameValue(sur["at"](3), LO);

// Nullish receivers throw TypeError for computed access.
assert.throws(TypeError, () => null["length"]);
assert.throws(TypeError, () => undefined[0]);
assert.throws(TypeError, () => null["toString"]());
assert.throws(TypeError, () => undefined["slice"](0));
