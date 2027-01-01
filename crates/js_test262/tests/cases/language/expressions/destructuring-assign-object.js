/*---
description: Object destructuring assignment with defaults, member targets, and rest
---*/
const target = { x: 0 };
let y, rest;
({ a: target.x, y = 99, ...rest } = { a: 42, c: 3, d: 4 });
assert.sameValue(target.x, 42);
assert.sameValue(y, 99);
assert.sameValue(rest.c, 3);
assert.sameValue("a" in rest, false);
