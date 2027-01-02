/*---
description: strict assignment and delete honor property attributes
flags: [onlyStrict]
---*/
const obj = {};
Object.defineProperty(obj, "ro", {
    value: 1,
    writable: false,
    enumerable: true,
    configurable: false,
});
Object.defineProperty(obj, "getterOnly", {
    get() { return 5; },
    enumerable: true,
    configurable: true,
});

assert.throws(TypeError, function() { obj.ro = 2; });
assert.throws(TypeError, function() { obj.getterOnly = 3; });
assert.throws(TypeError, function() { delete obj.ro; });
assert.sameValue(obj.ro, 1);
assert.sameValue(obj.getterOnly, 5);

assert.sameValue(delete obj.getterOnly, true);
assert.sameValue("getterOnly" in obj, false);
