/*---
description: WeakMap constructor consumes iterables via the iterator protocol and closes on errors
features: [WeakMap]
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
const v1 = {};
const k2 = {};
const v2 = {};
const wm = new WeakMap(makeIterable([[k1, v1], [k2, v2]]));
assert.sameValue(wm.get(k1), v1);
assert.sameValue(wm.get(k2), v2);
assert.sameValue(log.join(","), "next0,next1,next2");

log.length = 0;
assert.throws(TypeError, function() {
    new WeakMap(makeIterable([1]));
});
assert.sameValue(log.join(","), "next0,return");

log.length = 0;
const badPair = {
    get 0() {
        throw new Error("keyget");
    },
};
let keyErr;
try {
    new WeakMap(makeIterable([badPair]));
} catch (e) {
    keyErr = e;
}
assert.sameValue(keyErr.message, "keyget");
assert.sameValue(log.join(","), "next0,return");

log.length = 0;
const origSet = WeakMap.prototype.set;
let adderErr;
try {
    WeakMap.prototype.set = function() {
        throw new Error("adder");
    };
    new WeakMap(makeIterable([[k1, 1]]));
} catch (e) {
    adderErr = e;
} finally {
    WeakMap.prototype.set = origSet;
}
assert.sameValue(adderErr.message, "adder");
assert.sameValue(log.join(","), "next0,return");

assert.throws(TypeError, function() {
    new WeakMap(1);
});
