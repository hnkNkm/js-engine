/*---
description: for await iterates sync and async iterables and awaits yielded values
flags: [async]
features: [async-iteration]
---*/
const out = [];
async function main() {
    let sum = 0;
    for await (const v of [Promise.resolve(1), 2, Promise.resolve(3)]) sum += v;
    out.push("arr:" + sum);

    let s = "";
    for await (const c of "ab") s += c;
    out.push("str:" + s);

    const syncIterable = {
        [Symbol.iterator]() {
            let i = 0;
            return {
                next() {
                    return i < 2
                        ? { value: Promise.resolve(i++ * 10), done: false }
                        : { value: undefined, done: true };
                }
            };
        }
    };
    const syncVals = [];
    for await (const v of syncIterable) syncVals.push(v);
    out.push("sync:" + syncVals.join(","));

    const asyncIterable = {
        [Symbol.asyncIterator]() {
            let i = 0;
            return {
                next() {
                    return Promise.resolve(
                        i < 2
                            ? { value: Promise.resolve(5 + i++), done: false }
                            : { done: true }
                    );
                }
            };
        }
    };
    const asyncVals = [];
    for await (const v of asyncIterable) asyncVals.push(v);
    out.push("async:" + asyncVals.join(","));

    assert.sameValue(out.join("|"), "arr:6|str:ab|sync:0,10|async:[object Promise],[object Promise]");
    $DONE();
}
main().catch((e) => $DONE(e));
