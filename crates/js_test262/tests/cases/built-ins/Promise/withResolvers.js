/*---
description: Promise.withResolvers returns promise, resolve, and reject
flags: [async]
---*/
const { promise, resolve } = Promise.withResolvers();
resolve(42);
promise.then((v) => {
    assert.sameValue(v, 42);
    $DONE();
});
