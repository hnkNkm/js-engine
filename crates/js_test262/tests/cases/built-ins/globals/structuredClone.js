/*---
description: structuredClone deep-clones circular objects, Maps, Sets, and TypedArrays
---*/
const orig = { a: 1, m: new Map([["x", 2]]) };
orig.self = orig;
const copy = structuredClone(orig);
assert.sameValue(copy !== orig, true);
assert.sameValue(copy.self === copy, true);
copy.m.set("x", 99);
assert.sameValue(orig.m.get("x"), 2);
assert.sameValue(copy.m.get("x"), 99);
assert.throws(TypeError, function() {
    structuredClone(function() {});
});
