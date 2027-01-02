/*---
description: WeakRef accepts all CanBeHeldWeakly targets and rejects primitives/registered symbols
features: [WeakRef]
---*/
const fn = function named() {};
const arrow = () => 1;
const bound = fn.bind(null);
const arr = [];
const obj = {};
const sym = Symbol("weak");
const wellKnown = Symbol.iterator;
const keys = [
    ["fn", fn],
    ["arrow", arrow],
    ["bound", bound],
    ["arr", arr],
    ["obj", obj],
    ["Object", Object],
    ["Array", Array],
    ["max", Math.max],
    ["sym", sym],
    ["wellKnown", wellKnown],
];
for (const [name, key] of keys) {
    const ref = new WeakRef(key);
    assert.sameValue(ref.deref() === key, true, name);
}
assert.throws(TypeError, function() {
    new WeakRef(Symbol.for("reg"));
});
for (const bad of [1, "x", null, undefined, true]) {
    assert.throws(TypeError, function() {
        new WeakRef(bad);
    });
}
assert.throws(TypeError, function() {
    new WeakRef();
});
