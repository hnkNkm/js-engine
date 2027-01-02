/*---
description: Promise resolution absorbs thenables with idempotent settler guards
flags: [async]
---*/
let thenCalls = 0;
const thenable = {
    then(resolve) {
        thenCalls += 1;
        resolve("assimilated");
        resolve("ignored");
    }
};

Promise.resolve(thenable).then((value) => {
    assert.sameValue(value, "assimilated");
    assert.sameValue(thenCalls, 1);
    return { then(resolve) { resolve("chained"); } };
}).then((value) => {
    assert.sameValue(value, "chained");
    return new Promise((resolve) => {
        resolve({ get then() { throw new Error("getter"); } });
    }).catch((err) => {
        assert.sameValue(err.message, "getter");
        return Promise.resolve("next");
    });
}).then((value) => {
    assert.sameValue(value, "next");
    $DONE();
}).catch($DONE);
