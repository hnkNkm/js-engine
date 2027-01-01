/*---
description: WeakSet add, has, and delete
features: [WeakSet]
---*/
const ws = new WeakSet();
const item = {};
assert.sameValue(ws.has(item), false);
ws.add(item);
assert.sameValue(ws.has(item), true);
assert.sameValue(ws.delete(item), true);
assert.sameValue(ws.has(item), false);
