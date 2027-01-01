/*---
description: ES2025 Set composition and predicate methods
---*/
const a = new Set([1, 2, 3]);
const b = new Set([2, 3, 4]);
assert.sameValue([...a.union(b)].join(","), "1,2,3,4");
assert.sameValue([...a.intersection(b)].join(","), "2,3");
assert.sameValue([...a.difference(b)].join(","), "1");
assert.sameValue([...a.symmetricDifference(b)].join(","), "1,4");
assert.sameValue(new Set([1, 2]).isSubsetOf(a), true);
assert.sameValue(a.isSupersetOf(new Set([2, 3])), true);
assert.sameValue(a.isDisjointFrom(new Set([9])), true);
