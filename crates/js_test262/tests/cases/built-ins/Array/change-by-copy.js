/*---
description: ES2023 non-mutating Array methods toReversed, toSorted, toSpliced, with
---*/
const src = [3, 1, 2];
assert.sameValue(src.toReversed().join(","), "2,1,3");
assert.sameValue(src.toSorted().join(","), "1,2,3");
assert.sameValue(src.toSpliced(1, 1, 9, 8).join(","), "3,9,8,2");
assert.sameValue(src.with(-1, 42).join(","), "3,1,42");
assert.sameValue(src.join(","), "3,1,2");
assert.throws(RangeError, function() {
    src.with(99, 0);
});
