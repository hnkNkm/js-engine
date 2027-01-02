/*---
description: dynamic import returns a live namespace object
flags: [module]
---*/
const ns = await import("./live-bindings_FIXTURE.js");
const before = ns.count;
assert.sameValue(ns.inc(), before + 1);
assert.sameValue(ns.count, before + 1);
const aliasBefore = ns.alias;
ns.bump();
assert.sameValue(ns.alias, aliasBefore + 3);
assert.sameValue(ns.default, aliasBefore + 3);

export const ok = true;
