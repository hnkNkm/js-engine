/*---
description: Object.defineProperty, seal, preventExtensions, and freeze
---*/
const obj = { a: 1 };
Object.defineProperty(obj, "hidden", { value: 42, enumerable: false, writable: true, configurable: true });
assert.sameValue(obj.hidden, 42);
assert.sameValue(obj.propertyIsEnumerable("a"), true);
assert.sameValue(obj.propertyIsEnumerable("hidden"), false);
Object.seal(obj);
assert.sameValue(Object.isSealed(obj), true);
assert.sameValue(Object.isExtensible(obj), false);
Object.freeze(obj);
assert.sameValue(Object.isFrozen(obj), true);
