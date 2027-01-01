/*---
description: Map.groupBy groups iterable items using SameValueZero keys
---*/
const m = Map.groupBy([1, 2, 3, 4], (x) => x % 2);
assert.sameValue(m.get(0).join(","), "2,4");
assert.sameValue(m.get(1).join(","), "1,3");
