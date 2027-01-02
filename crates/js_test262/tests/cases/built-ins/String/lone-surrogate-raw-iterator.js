/*---
description: String iterator and String.raw preserve lone UTF-16 surrogate code units
---*/
const hi = "\uD800";
const lo = "\uDC00";
const s = hi + "a" + lo;

const it = s[Symbol.iterator]();
const codes = [];
for (let r = it.next(); !r.done; r = it.next()) {
    codes.push(r.value.charCodeAt(0));
}
assert.sameValue(codes.join(","), "55296,97,56320");

assert.sameValue(String.raw`\u{1F600}${hi}\n`, "\\u{1F600}" + hi + "\\n");
assert.sameValue(String.raw({ raw: [hi, lo] }, "x"), hi + "x" + lo);
assert.sameValue(String.raw({ raw: ["a", "b", "c"] }, hi, lo), "a" + hi + "b" + lo + "c");
