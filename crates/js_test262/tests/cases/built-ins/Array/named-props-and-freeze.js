/*---
description: Array supports named properties, length truncation, and Object.freeze
flags: [onlyStrict]
---*/
const arr = [1, 2, 3, 4];
arr.meta = "ok";
arr.length = 2;
assert.sameValue(arr.join(","), "1,2");
assert.sameValue(arr.meta, "ok");
assert.sameValue("meta" in arr, true);
Object.freeze(arr);
assert.sameValue(Object.isFrozen(arr), true);
assert.throws(TypeError, function() {
    arr[0] = 9;
});
