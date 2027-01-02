/*---
description: WeakMap accepts all CanBeHeldWeakly keys and rejects primitives/registered symbols
features: [WeakMap]
---*/
const wm = new WeakMap();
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
let i = 0;
for (const [name, key] of keys) {
    wm.set(key, ++i);
    assert.sameValue(wm.get(key), i, name);
    assert.sameValue(wm.has(key), true, name);
}
assert.sameValue(wm.delete(fn), true);
assert.sameValue(wm.has(fn), false);
assert.sameValue(wm.get(fn), undefined);

const ctorWm = new WeakMap([[fn, 10], [arr, 20], [sym, 30], [Object, 40]]);
assert.sameValue(ctorWm.get(fn), 10);
assert.sameValue(ctorWm.get(arr), 20);
assert.sameValue(ctorWm.get(sym), 30);
assert.sameValue(ctorWm.get(Object), 40);

function* entries() {
    yield [arrow, "arrow"];
    yield [bound, "bound"];
}
const genWm = new WeakMap(entries());
assert.sameValue(genWm.get(arrow), "arrow");
assert.sameValue(genWm.get(bound), "bound");
new WeakMap(null);
new WeakMap(undefined);

assert.throws(TypeError, function() {
    wm.set(Symbol.for("reg"), 1);
});
assert.throws(TypeError, function() {
    new WeakMap([[Symbol.for("reg"), 1]]);
});
for (const bad of [1, "x", null, undefined, true]) {
    assert.throws(TypeError, function() {
        wm.set(bad, 1);
    });
    assert.sameValue(wm.get(bad), undefined);
    assert.sameValue(wm.has(bad), false);
    assert.sameValue(wm.delete(bad), false);
}
for (const bad of [1, "x", null, undefined, true, Symbol.for("reg")]) {
    assert.sameValue(wm.get(bad), undefined);
    assert.sameValue(wm.has(bad), false);
    assert.sameValue(wm.delete(bad), false);
}
