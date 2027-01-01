/*---
description: Generator yields values in sequence and completes with done=true
features: [generators]
---*/
function* gen() {
    yield 1;
    yield 2;
    return 3;
}
const g = gen();
let r = g.next();
assert.sameValue(r.value, 1);
assert.sameValue(r.done, false);
r = g.next();
assert.sameValue(r.value, 2);
assert.sameValue(r.done, false);
r = g.next();
assert.sameValue(r.value, 3);
assert.sameValue(r.done, true);
r = g.next();
assert.sameValue(r.value, undefined);
assert.sameValue(r.done, true);
