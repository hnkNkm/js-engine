/*---
description: WeakSet constructor consumes iterables via the iterator protocol and closes on errors
features: [WeakSet]
---*/
const log = [];
function makeIterable(items) {
    return {
        [Symbol.iterator]() {
            let i = 0;
            return {
                next() {
                    log.push("next" + i);
                    if (i >= items.length) {
                        return { done: true };
                    }
                    return { value: items[i++], done: false };
                },
                return() {
                    log.push("return");
                    return { done: true };
                },
            };
        },
    };
}

const k1 = {};
const k2 = {};
const ws = new WeakSet(makeIterable([k1, k2]));
assert.sameValue(ws.has(k1), true);
assert.sameValue(ws.has(k2), true);
assert.sameValue(log.join(","), "next0,next1,next2");

log.length = 0;
assert.throws(TypeError, function() {
    new WeakSet(makeIterable([1]));
});
assert.sameValue(log.join(","), "next0,return");

log.length = 0;
const origAdd = WeakSet.prototype.add;
let adderErr;
try {
    WeakSet.prototype.add = function() {
        throw new Error("wadder");
    };
    new WeakSet(makeIterable([k1]));
} catch (e) {
    adderErr = e;
} finally {
    WeakSet.prototype.add = origAdd;
}
assert.sameValue(adderErr.message, "wadder");
assert.sameValue(log.join(","), "next0,return");

assert.throws(TypeError, function() {
    new WeakSet(1);
});
