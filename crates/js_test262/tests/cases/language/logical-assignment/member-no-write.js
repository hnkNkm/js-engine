/*---
description: Logical assignment skips setter when short-circuited
features: [logical-assignment-operators]
---*/
let calls = 0;
const o = {
    _v: 1,
    get v() { return this._v; },
    set v(x) { calls++; this._v = x; },
};
o.v ||= 2;
o.v ??= 3;
assert.sameValue(calls, 0);
o.v &&= 4;
assert.sameValue(calls, 1);
assert.sameValue(o.v, 4);
