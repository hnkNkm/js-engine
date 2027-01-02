/*---
description: module namespace objects are immutable, non-extensible, and tagged
flags: [module]
---*/
import * as ns from "./namespace-immutability_FIXTURE.js";

assert.sameValue(Object.keys(ns).sort().join(","), "default,x,y");
assert.sameValue(Object.isExtensible(ns), false);
assert.sameValue(Object.getPrototypeOf(ns), null);
assert.sameValue(Object.prototype.toString.call(ns), "[object Module]");
assert.sameValue(Object.prototype.toString.call(ns), "[object Module]");

assert.throws(TypeError, () => { ns.x = 5; });
assert.throws(TypeError, () => { delete ns.x; });
assert.sameValue(ns.x, 1);
assert.sameValue("x" in ns, true);
assert.sameValue("missing" in ns, false);

export const ok = true;
