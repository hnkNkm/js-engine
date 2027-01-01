/*---
description: WeakMap set, get, has, and delete
features: [WeakMap]
---*/
const wm = new WeakMap();
const key = {};
assert.sameValue(wm.has(key), false);
wm.set(key, 42);
assert.sameValue(wm.has(key), true);
assert.sameValue(wm.get(key), 42);
assert.sameValue(wm.delete(key), true);
assert.sameValue(wm.has(key), false);
