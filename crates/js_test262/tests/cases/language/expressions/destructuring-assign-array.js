/*---
description: Array destructuring assignment with swap, holes, and rest
---*/
let a = 1, b = 2;
[a, b] = [b, a];
assert.sameValue(a, 2);
assert.sameValue(b, 1);

let mid, rest;
[, mid, ...rest] = [10, 20, 30, 40];
assert.sameValue(mid, 20);
assert.sameValue(rest.join(","), "30,40");
