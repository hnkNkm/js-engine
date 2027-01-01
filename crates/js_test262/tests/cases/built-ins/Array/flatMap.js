/*---
description: Array.prototype.flatMap maps and flattens one level
---*/
const out = [1, 2, 3].flatMap((x) => [x, x * 2]);
assert.sameValue(out.join(","), "1,2,2,4,3,6");
