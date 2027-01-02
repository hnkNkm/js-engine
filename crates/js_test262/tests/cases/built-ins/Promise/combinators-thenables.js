/*---
description: Promise combinators assimilate thenables and handle empty iterables
flags: [async]
---*/
const delayed = (value) => ({
    then(resolve) { queueMicrotask(() => resolve(value)); }
});
const rejected = (reason) => ({
    then(_resolve, reject) { queueMicrotask(() => reject(reason)); }
});

Promise.all([delayed(1), 2, Promise.resolve(3)]).then((arr) => {
    assert.sameValue(arr.join(","), "1,2,3");
    return Promise.all([]);
}).then((arr) => {
    assert.sameValue(arr.length, 0);
    return Promise.allSettled([delayed("x"), rejected("y")]);
}).then((arr) => {
    assert.sameValue(arr[0].status, "fulfilled");
    assert.sameValue(arr[0].value, "x");
    assert.sameValue(arr[1].status, "rejected");
    assert.sameValue(arr[1].reason, "y");
    return Promise.race([rejected("fast")]);
}).catch((err) => {
    assert.sameValue(err, "fast");
    return Promise.any([rejected("n1"), delayed("win")]);
}).then((value) => {
    assert.sameValue(value, "win");
    return Promise.any([rejected("a"), rejected("b")]);
}).then(() => {
    throw new Error("Promise.any should reject");
}).catch((err) => {
    if (err instanceof AggregateError) {
        assert.sameValue(err.errors.join(","), "a,b");
        $DONE();
        return;
    }
    $DONE(err);
});
