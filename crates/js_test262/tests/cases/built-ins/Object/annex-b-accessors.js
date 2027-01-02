/*---
description: Object.prototype Annex B __defineGetter__/__defineSetter__/__lookupGetter__/__lookupSetter__
---*/
const o = {};
function g() {
    return 42;
}
let setv = 0;
function s(v) {
    setv = v;
}

assert.sameValue(Object.prototype.__defineGetter__.call(o, "x", g), undefined);
const d = Object.getOwnPropertyDescriptor(o, "x");
assert.sameValue(d.get, g);
assert.sameValue(d.set, undefined);
assert.sameValue(d.enumerable, true);
assert.sameValue(d.configurable, true);
assert.sameValue(o.x, 42);

assert.sameValue(Object.prototype.__defineSetter__.call(o, "y", s), undefined);
o.y = 7;
assert.sameValue(setv, 7);
const dy = Object.getOwnPropertyDescriptor(o, "y");
assert.sameValue(dy.get, undefined);
assert.sameValue(dy.set, s);
assert.sameValue(dy.enumerable, true);
assert.sameValue(dy.configurable, true);

const o2 = {};
Object.prototype.__defineGetter__.call(o2, "z", g);
Object.prototype.__defineSetter__.call(o2, "z", s);
assert.sameValue(Object.prototype.__lookupGetter__.call(o2, "z"), g);
assert.sameValue(Object.prototype.__lookupSetter__.call(o2, "z"), s);
assert.sameValue(o2.z, 42);
o2.z = 5;
assert.sameValue(setv, 5);

const p = Object.create(o2);
assert.sameValue(Object.prototype.__lookupGetter__.call(p, "z"), g);
assert.sameValue(Object.prototype.__lookupSetter__.call(p, "z"), s);
const q = Object.create(p);
Object.defineProperty(q, "z", { value: 1 });
assert.sameValue(Object.prototype.__lookupGetter__.call(q, "z"), undefined);
assert.sameValue(Object.prototype.__lookupSetter__.call(q, "z"), undefined);
const r = {};
Object.defineProperty(r, "d", { value: 1 });
const pr = Object.create(r);
assert.sameValue(Object.prototype.__lookupGetter__.call(pr, "d"), undefined);
assert.sameValue(Object.prototype.__lookupGetter__.call({}, "missing"), undefined);
assert.sameValue(Object.prototype.__lookupSetter__.call({}, "missing"), undefined);

const n = {};
Object.prototype.__defineGetter__.call(n, 3, g);
assert.sameValue(Object.prototype.__lookupGetter__.call(n, "3"), g);
assert.sameValue(n[3], 42);
const sym = Symbol("k");
const so = {};
Object.prototype.__defineGetter__.call(so, sym, g);
assert.sameValue(Object.prototype.__lookupGetter__.call(so, sym), g);
assert.sameValue(so[sym], 42);

assert.throws(TypeError, function() {
    Object.prototype.__defineGetter__.call({}, "a", 1);
});
assert.throws(TypeError, function() {
    Object.prototype.__defineSetter__.call({}, "a", 1);
});
assert.throws(TypeError, function() {
    Object.prototype.__defineGetter__.call(null, "a", g);
});
assert.throws(TypeError, function() {
    Object.prototype.__defineSetter__.call(undefined, "a", g);
});
assert.throws(TypeError, function() {
    Object.prototype.__lookupGetter__.call(null, "a");
});
assert.throws(TypeError, function() {
    Object.prototype.__lookupSetter__.call(undefined, "a");
});
assert.sameValue(Object.prototype.__defineGetter__.call(1, "a", g), undefined);
assert.sameValue(Object.prototype.__lookupGetter__.call("abc", "length"), undefined);
