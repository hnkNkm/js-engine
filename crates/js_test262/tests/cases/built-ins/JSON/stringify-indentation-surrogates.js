/*---
description: JSON.stringify indentation preserves lone surrogates and clamps space per spec
---*/
const HI = "\uD801";
const LO = "\uDC00";

assert.sameValue(JSON.stringify({ a: 1 }, null, HI), "{\n" + HI + "\"a\": 1\n}");
assert.sameValue(JSON.stringify({ a: 1 }, null, HI + LO), "{\n" + HI + LO + "\"a\": 1\n}");
assert.sameValue(JSON.stringify({ a: 1 }, null, new String(LO)), "{\n" + LO + "\"a\": 1\n}");
const custom = new String("xx");
custom.toString = () => HI;
assert.sameValue(JSON.stringify({ a: 1 }, null, custom), "{\n" + HI + "\"a\": 1\n}");

assert.sameValue(JSON.stringify({ a: 1 }, null, 2), "{\n  \"a\": 1\n}");
assert.sameValue(JSON.stringify({ a: 1 }, null, 100), "{\n          \"a\": 1\n}");
assert.sameValue(JSON.stringify({ a: 1 }, null, 0), "{\"a\":1}");
assert.sameValue(JSON.stringify({ a: 1 }, null, -1), "{\"a\":1}");
assert.sameValue(JSON.stringify({ a: 1 }, null, NaN), "{\"a\":1}");
assert.sameValue(JSON.stringify({ a: 1 }, null, 1.9), "{\n \"a\": 1\n}");
assert.sameValue(JSON.stringify({ a: 1 }, null, "123456789012345"), "{\n1234567890\"a\": 1\n}");
assert.sameValue(JSON.stringify({ a: 1 }, null, { toString() { return HI; } }), "{\"a\":1}");
assert.sameValue(
    JSON.stringify({ a: [1] }, null, HI),
    "{\n" + HI + "\"a\": [\n" + HI + HI + "1\n" + HI + "]\n}"
);
