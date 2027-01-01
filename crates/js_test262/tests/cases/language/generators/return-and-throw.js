/*---
description: Generator return() closes generator and throw() enters catch block
features: [generators]
---*/
function* f() {
    try {
        yield 1;
        yield 2;
    } catch (e) {
        yield e;
    }
}
const g1 = f();
assert.sameValue(g1.next().value, 1);
assert.sameValue(g1.throw("err").value, "err");
assert.sameValue(g1.next().done, true);

const g2 = f();
assert.sameValue(g2.next().value, 1);
const ret = g2.return(7);
assert.sameValue(ret.value, 7);
assert.sameValue(ret.done, true);
assert.sameValue(g2.next().done, true);
