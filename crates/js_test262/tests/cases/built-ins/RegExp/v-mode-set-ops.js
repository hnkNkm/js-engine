/*---
description: v-mode set subtraction, intersection, string disjunctions, and reserved punctuators
---*/
assert.sameValue(/^[\p{ASCII}--\p{Decimal_Number}]+$/v.test("abcXYZ"), true);
assert.sameValue(/^[\p{ASCII}--\p{Decimal_Number}]+$/v.test("a1"), false);
assert.sameValue(/^[\p{ASCII}&&\p{Alphabetic}]+$/v.test("abc"), true);
assert.sameValue(/^[[a-z]--[aeiou]]+$/v.test("bcdf"), true);
assert.sameValue(/^[[a-z]--[aeiou]]+$/v.test("a"), false);
assert.sameValue(/^[[a-z]&&[^aeiou]]+$/v.test("bcdf"), true);
assert.sameValue(/^[a--b]$/v.test("a"), true);
assert.sameValue(/^[a--b]$/v.test("b"), false);
assert.sameValue(/^[\q{ab|cd}]$/v.test("ab"), true);
assert.sameValue(/^[\q{ab|cd}]$/v.test("cd"), true);
assert.sameValue(/^[\q{ab|cd}]$/v.test("a"), false);
assert.sameValue(/^[\q{ab|cd}--\q{AB}]$/iv.test("cd"), true);
assert.sameValue(/^[\q{ab|cd}--\q{AB}]$/iv.test("ab"), false);
assert.sameValue(/^[\q{ab|cd}&&\q{AB}]$/iv.test("ab"), true);
assert.sameValue(/^[\q{ab|cd}&&\q{AB}]$/iv.test("cd"), false);
assert.sameValue(/^[!]$/v.test("!"), true);
assert.throws(SyntaxError, () => new RegExp("[!!]", "v"));
assert.throws(SyntaxError, () => new RegExp("[##]", "v"));
assert.throws(SyntaxError, () => new RegExp("[a&&]", "v"));
assert.throws(SyntaxError, () => new RegExp("[a--]", "v"));
