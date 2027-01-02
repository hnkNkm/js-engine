/*---
description: Promise.prototype.finally waits for its callback and preserves the outcome
flags: [async]
---*/
const events = [];
Promise.resolve("value").finally(function () {
    assert.sameValue(arguments.length, 0);
    events.push("call");
    return { then(resolve) { events.push("thenable"); resolve("ignored"); } };
}).then((value) => {
    assert.sameValue(value, "value");
    return Promise.reject("reason").finally(() => "ignored").then(() => {
        throw new Error("finally should preserve rejection");
    }, (reason) => {
        assert.sameValue(reason, "reason");
        return Promise.resolve("v").finally(() => {
            throw new RangeError("boom");
        });
    });
}).catch((err) => {
    assert.sameValue(err instanceof RangeError, true);
    assert.sameValue(err.message, "boom");
    assert.sameValue(events.join(","), "call,thenable");
    $DONE();
}).catch($DONE);
