/*---
description: for await supports break and propagates iterator errors and invalid results
flags: [async]
features: [async-iteration]
---*/
async function main() {
    const state = { calls: 0 };
    const brk = [];
    for await (const v of {
        [Symbol.asyncIterator]() {
            let i = 0;
            return {
                next() {
                    state.calls++;
                    return Promise.resolve({ value: i++, done: false });
                }
            };
        }
    }) {
        brk.push(v);
        if (v === 2) break;
    }
    assert.sameValue(brk.join(","), "0,1,2");
    assert.sameValue(state.calls, 3);

    let caught = "";
    try {
        for await (const v of [1, Promise.reject("boom")]) {}
    } catch (e) {
        caught = "val:" + e;
    }
    assert.sameValue(caught, "val:boom");

    let nextRejection = "";
    try {
        for await (const v of {
            [Symbol.asyncIterator]() {
                return { next() { return Promise.reject("next"); } };
            }
        }) {}
    } catch (e) {
        nextRejection = "next:" + e;
    }
    assert.sameValue(nextRejection, "next:next");

    let badResult = false;
    try {
        for await (const v of {
            [Symbol.asyncIterator]() {
                return { next() { return Promise.resolve(42); } };
            }
        }) {}
    } catch (e) {
        badResult = e instanceof TypeError;
    }
    assert.sameValue(badResult, true);
    $DONE();
}
main().catch((e) => $DONE(e));
