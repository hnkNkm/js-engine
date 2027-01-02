/*---
description: Exported destructuring declarations initialize bindings and defaults correctly
flags: [module]
---*/
export const { a, b: [c, d = 4] } = { a: 1, b: [2] };
export let [e, ...rest] = [5, 6, 7];
export var { x: { y = 9 } = {} } = {};

assert.sameValue(a, 1);
assert.sameValue(c, 2);
assert.sameValue(d, 4);
assert.sameValue(e, 5);
assert.sameValue(rest.join(","), "6,7");
assert.sameValue(y, 9);
export const ok = true;
