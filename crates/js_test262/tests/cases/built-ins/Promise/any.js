/*---
description: Promise.any fulfills on first success and rejects with AggregateError
flags: [async]
---*/
Promise.any([Promise.reject("a"), Promise.resolve("ok")]).then((v) => {
    assert.sameValue(v, "ok");
    return Promise.any([Promise.reject(1), Promise.reject(2)]);
}).catch((err) => {
    assert.sameValue(err instanceof AggregateError, true);
    assert.sameValue(err.errors.join(","), "1,2");
    $DONE();
});
