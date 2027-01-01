/*---
description: Object.groupBy returns null-prototype grouped object
---*/
const g = Object.groupBy([1, 2, 3, 4], (x) => x % 2 === 0 ? "even" : "odd");
assert.sameValue(Object.getPrototypeOf(g), null);
assert.sameValue(g.even.join(","), "2,4");
assert.sameValue(g.odd.join(","), "1,3");
