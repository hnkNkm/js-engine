/*---
description: Array.prototype.findLast and findLastIndex scan backwards
---*/
const nums = [1, 4, 2, 5, 3];
assert.sameValue(nums.findLast((x) => x > 3), 5);
assert.sameValue(nums.findLastIndex((x) => x > 3), 3);
assert.sameValue(nums.findLast((x) => x > 10), undefined);
assert.sameValue(nums.findLastIndex((x) => x > 10), -1);
