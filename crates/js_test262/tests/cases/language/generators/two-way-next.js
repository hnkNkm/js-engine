/*---
description: Generator passes arguments from next(value) into yield expression
features: [generators]
---*/
function* echo() {
    const a = yield "first";
    const b = yield a * 2;
    return b + 1;
}
const g = echo();
assert.sameValue(g.next(999).value, "first");
assert.sameValue(g.next(5).value, 10);
assert.sameValue(g.next(41).value, 42);
