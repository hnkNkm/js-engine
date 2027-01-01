/*---
description: Promise.try wraps synchronous return values and thrown errors
flags: [async]
---*/
Promise.try((a, b) => a + b, 20, 22).then((sum) => {
    assert.sameValue(sum, 42);
    return Promise.try(() => { throw new RangeError("bad"); });
}).catch((e) => {
    assert.sameValue(e.name, "RangeError");
    $DONE();
});
