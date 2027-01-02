/*---
description: WeakSet accepts all CanBeHeldWeakly keys and rejects primitives/registered symbols
features: [WeakSet]
---*/
const ws = new WeakSet();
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
    ws.add(key);
    assert.sameValue(ws.has(key), true, name);
}
assert.sameValue(ws.delete(fn), true);
assert.sameValue(ws.has(fn), false);

const ctorWs = new WeakSet([fn, arr, sym, Object]);
assert.sameValue(ctorWs.has(fn), true);
assert.sameValue(ctorWs.has(arr), true);
assert.sameValue(ctorWs.has(sym), true);
assert.sameValue(ctorWs.has(Object), true);

function* items() {
    yield arrow;
    yield bound;
}
const genWs = new WeakSet(items());
assert.sameValue(genWs.has(arrow), true);
assert.sameValue(genWs.has(bound), true);
new WeakSet(null);
new WeakSet(undefined);

assert.throws(TypeError, function() {
    ws.add(Symbol.for("reg"));
});
assert.throws(TypeError, function() {
    new WeakSet([Symbol.for("reg")]);
});
for (const bad of [1, "x", null, undefined, true]) {
    assert.throws(TypeError, function() {
        ws.add(bad);
    });
    assert.sameValue(ws.has(bad), false);
    assert.sameValue(ws.delete(bad), false);
}
for (const bad of [1, "x", null, undefined, true, Symbol.for("reg")]) {
    assert.sameValue(ws.has(bad), false);
    assert.sameValue(ws.delete(bad), false);
}
