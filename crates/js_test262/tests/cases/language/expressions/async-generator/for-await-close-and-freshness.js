/*---
description: for await closes async/sync iterators and for-let bindings are fresh per iteration
flags: [async]
features: [async-iteration]
---*/
async function main() {
    const log = [];
    const asyncIterable = {
        [Symbol.asyncIterator]() {
            let i = 0;
            return {
                next() {
                    log.push("next");
                    return Promise.resolve(i < 5 ? { value: i++, done: false } : { done: true });
                },
                return(v) {
                    log.push("return:" + v);
                    return Promise.resolve({ value: v, done: true });
                }
            };
        }
    };
    for await (const v of asyncIterable) {
        if (v === 2) break;
    }
    assert.sameValue(log.join(","), "next,next,next,return:undefined");

    const syncLog = [];
    const syncIterable = {
        [Symbol.iterator]() {
            let i = 0;
            return {
                next() {
                    syncLog.push("next");
                    return i < 3 ? { value: i++, done: false } : { done: true };
                },
                return(v) {
                    syncLog.push("return:" + v);
                    return { value: v, done: true };
                }
            };
        }
    };
    for await (const v of syncIterable) {
        if (v === 1) break;
    }
    assert.sameValue(syncLog.join(","), "next,next,return:undefined");

    const err = new Error("body");
    let closed = false;
    let caught = false;
    const throwingIterable = {
        [Symbol.asyncIterator]() {
            let i = 0;
            return {
                next() {
                    return Promise.resolve({ value: i++, done: false });
                },
                return() {
                    closed = true;
                    return Promise.resolve({ done: true });
                }
            };
        }
    };
    try {
        for await (const v of throwingIterable) {
            if (v === 1) throw err;
        }
    } catch (e) {
        caught = e === err;
    }
    assert.sameValue(caught, true);
    assert.sameValue(closed, true);

    const fns = [];
    for (let i = 0; i < 3; i++) fns.push(() => i);
    assert.sameValue(fns.map((f) => f()).join(","), "0,1,2");

    const ofFns = [];
    for (let x of [1, 2, 3]) ofFns.push(() => x);
    assert.sameValue(ofFns.map((f) => f()).join(","), "1,2,3");

    const awaitFns = [];
    for await (let x of [1, 2, 3]) awaitFns.push(() => x);
    assert.sameValue(awaitFns.map((f) => f()).join(","), "1,2,3");
    $DONE();
}
main().catch((e) => $DONE(e));
