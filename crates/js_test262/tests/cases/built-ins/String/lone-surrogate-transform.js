/*---
description: Split, replace, slice, pad, repeat, and case methods preserve lone surrogates
---*/
const hi = "\uD800";
const lo = "\uDC00";
const s = "a" + hi + "b" + hi;

assert.sameValue(s.split(hi).join("|"), "a|b|");
assert.sameValue(s.replace(hi, "X"), "aXb" + hi);
assert.sameValue(s.replaceAll(hi, "X"), "aXbX");
assert.sameValue(s.replace(hi, (m) => m.charCodeAt(0).toString(16)), "ad800b" + hi);
assert.sameValue(("x" + hi + "y").slice(1, 2), hi);
assert.sameValue(("x" + hi + "y").substring(1, 2), hi);
assert.sameValue(("x" + hi + "y").substr(1, 1), hi);
assert.sameValue(hi.repeat(3), hi + hi + hi);
assert.sameValue(hi.padStart(3, "x"), "xx" + hi);
assert.sameValue(hi.padEnd(3, "x"), hi + "xx");
assert.sameValue(lo.padStart(2, hi), hi + lo);
assert.sameValue(hi.toUpperCase(), hi);
assert.sameValue(hi.toLowerCase(), hi);
assert.sameValue(lo.toUpperCase(), lo);
assert.sameValue((hi + lo).toUpperCase(), hi + lo);
assert.sameValue(("a" + lo).concat(hi), "a" + lo + hi);
