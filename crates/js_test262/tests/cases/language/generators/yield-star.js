/*---
description: yield* delegates iteration and evaluates to inner return value
features: [generators]
---*/
function* inner() {
    yield 10;
    yield 20;
    return 30;
}
function* outer() {
    const ret = yield* inner();
    yield ret;
}
assert.sameValue([...outer()].join(","), "10,20,30");
