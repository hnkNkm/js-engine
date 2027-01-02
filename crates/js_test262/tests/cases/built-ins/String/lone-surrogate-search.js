/*---
description: Search and trim methods preserve lone UTF-16 surrogates
---*/
const hi = "\uD800";
const lo = "\uDC00";
const pair = "\uD83D\uDE00";
const text = "a" + hi + "b";

assert.sameValue(text.length, 3);
assert.sameValue(text.indexOf(hi), 1);
assert.sameValue(text.lastIndexOf(hi), 1);
assert.sameValue(text.includes(hi), true);
assert.sameValue(text.startsWith("a" + hi), true);
assert.sameValue(text.endsWith(hi + "b"), true);
assert.sameValue((hi + hi).indexOf(hi, 1), 1);
assert.sameValue((hi + lo).indexOf(lo), 1);
assert.sameValue((pair + hi).lastIndexOf(hi), 2);
assert.sameValue(text.indexOf("b"), 2);

const padded = " \t" + hi + "\n ";
assert.sameValue(padded.trim(), hi);
assert.sameValue(padded.trimStart(), hi + "\n ");
assert.sameValue(padded.trimEnd(), " \t" + hi);
assert.sameValue(lo.trim(), lo);
