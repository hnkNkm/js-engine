/*---
description: for await is allowed at module top level and awaits iterated values
flags: [module]
features: [async-iteration, top-level-await]
---*/
const vals = [];
for await (const v of [Promise.resolve(1), 2, Promise.resolve(3)]) vals.push(v);

const asyncIterable = {
    [Symbol.asyncIterator]() {
        let i = 0;
        return {
            next() {
                return Promise.resolve(
                    i < 2 ? { value: Promise.resolve(10 + i++), done: false } : { done: true }
                );
            }
        };
    }
};
for await (const v of asyncIterable) vals.push(v);

export const out = vals.join(",");
assert.sameValue(out, "1,2,3,[object Promise],[object Promise]");
