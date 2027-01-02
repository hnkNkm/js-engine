/*---
description: Module namespace keys are sorted and descriptors have namespace attributes
flags: [module]
---*/
import * as ns from "./namespace-descriptors-order_FIXTURE.js";

assert.sameValue(Object.keys(ns).join(","), "a,b,default,z");
assert.sameValue(Object.getPrototypeOf(ns), null);
assert.sameValue(Object.isExtensible(ns), false);
assert.sameValue(Object.prototype.toString.call(ns), "[object Module]");

const da = Object.getOwnPropertyDescriptor(ns, "a");
assert.sameValue(da.value, 2);
assert.sameValue(da.writable, true);
assert.sameValue(da.enumerable, true);
assert.sameValue(da.configurable, false);

const dd = Object.getOwnPropertyDescriptor(ns, "default");
assert.sameValue(dd.value, 3);
assert.sameValue(dd.writable, true);
assert.sameValue(dd.enumerable, true);
assert.sameValue(dd.configurable, false);

const db = Object.getOwnPropertyDescriptor(ns, "b");
assert.sameValue(typeof db.value, "function");
assert.sameValue(db.value(), 4);
assert.sameValue(db.writable, true);
assert.sameValue(db.enumerable, true);
assert.sameValue(db.configurable, false);

const tag = Object.getOwnPropertyDescriptor(ns, Symbol.toStringTag);
assert.sameValue(tag.value, "Module");
assert.sameValue(tag.writable, false);
assert.sameValue(tag.enumerable, false);
assert.sameValue(tag.configurable, false);

assert.sameValue(Reflect.ownKeys(ns).length, 5);
assert.throws(TypeError, () => { ns.a = 99; });
assert.throws(TypeError, () => { delete ns.a; });
assert.sameValue(ns.a, 2);

export const ok = true;
