/*---
description: RegExp flags, own flag properties, compile, unicode and unicodeSets basics
---*/
const r = /x/dgimsuy;
assert.sameValue(r.source, "x");
assert.sameValue(r.flags, "dgimsuy");
assert.sameValue(r.hasIndices, true);
assert.sameValue(r.global, true);
assert.sameValue(r.ignoreCase, true);
assert.sameValue(r.multiline, true);
assert.sameValue(r.dotAll, true);
assert.sameValue(r.sticky, true);
assert.sameValue(r.unicode, true);
assert.sameValue(r.unicodeSets, false);
assert.sameValue(r.lastIndex, 0);
assert.sameValue(/:\)/.flags, "");

const v = new RegExp("a", "v");
assert.sameValue(v.unicodeSets, true);
assert.sameValue(v.unicode, false);
assert.sameValue(/^.$/u.test("😀"), true);
assert.sameValue(/\u{1F600}/u.test("😀"), true);
assert.sameValue(/^\p{L}+$/u.test("héllo"), true);
assert.sameValue(/\p{Script=Greek}+/u.test("αβγ"), true);
assert.sameValue(/a/v.test("a"), true);

assert.throws(SyntaxError, function() {
    new RegExp("a", "gg");
});
assert.throws(SyntaxError, function() {
    new RegExp("a", "uv");
});
assert.sameValue(new RegExp("[a--b]", "v").test("a"), true);
assert.sameValue(new RegExp("[a--b]", "v").test("b"), false);
assert.throws(SyntaxError, function() {
    new RegExp("[a-z&&b]", "v");
});
assert.throws(SyntaxError, function() {
    new RegExp("\\p{Unknown}", "u");
});

const copied = new RegExp(/ab/gi);
assert.sameValue(copied.source, "ab");
assert.sameValue(copied.flags, "gi");
const c = /abc/g;
c.lastIndex = 4;
c.compile("b", "iy");
assert.sameValue(c.source, "b");
assert.sameValue(c.flags, "iy");
assert.sameValue(c.lastIndex, 0);
assert.sameValue(c.test("B"), true);
assert.sameValue(c.lastIndex, 1);
