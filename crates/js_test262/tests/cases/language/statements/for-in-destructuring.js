/*---
description: Destructuring declarations and assignments in for-in heads
---*/
const out = [];
for (const [k] in { a: 1, b: 2 }) out.push(k);
assert.sameValue(out.join(","), "a,b");
for (let { length } in { abc: 1, de: 2 }) out.push(length);
assert.sameValue(out.slice(-2).join(","), "3,2");
for (var [a] in { z: 1 }) {}
assert.sameValue(a, "z");
let p, q;
for ([p, q] in { xy: 1 }) {}
assert.sameValue(p + q, "xy");
let n;
for ({ length: n } in { abc: 1 }) {}
assert.sameValue(n, 3);
const fns = [];
for (let [ch] in { a: 1, b: 2 }) fns.push(() => ch);
assert.sameValue(fns.map((f) => f()).join(""), "ab");
