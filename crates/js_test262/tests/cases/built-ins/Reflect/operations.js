/*---
description: Reflect get, set, has, deleteProperty, and ownKeys
features: [Reflect]
---*/
const o = { a: 1, b: 2 };
assert.sameValue(Reflect.get(o, "a"), 1);
assert.sameValue(Reflect.set(o, "c", 3), true);
assert.sameValue(Reflect.has(o, "c"), true);
assert.sameValue(Reflect.deleteProperty(o, "b"), true);
assert.sameValue(Reflect.ownKeys(o).join(","), "a,c");
