/*---
description: FinalizationRegistry constructor, register, and unregister validation
features: [FinalizationRegistry]
---*/
assert.sameValue(typeof FinalizationRegistry, "function");
assert.sameValue(FinalizationRegistry.prototype[Symbol.toStringTag], "FinalizationRegistry");
assert.sameValue(
    Object.prototype.toString.call(new FinalizationRegistry(function() {})),
    "[object FinalizationRegistry]"
);
assert.throws(TypeError, function() {
    FinalizationRegistry(function() {});
});
assert.throws(TypeError, function() {
    new FinalizationRegistry(1);
});
assert.throws(TypeError, function() {
    new FinalizationRegistry();
});

const fr = new FinalizationRegistry(function() {});
assert.sameValue(typeof fr.register, "function");
assert.sameValue(typeof fr.unregister, "function");
const target = {};
const token = {};
assert.sameValue(fr.register(target, "held", token), undefined);
assert.sameValue(fr.unregister(token), true);
assert.sameValue(fr.unregister(token), false);
assert.sameValue(fr.unregister(1), false);

assert.throws(TypeError, function() {
    fr.register(1, "x");
});
assert.throws(TypeError, function() {
    fr.register(Symbol.for("reg"), "x");
});
assert.throws(TypeError, function() {
    fr.register(target, target);
});
assert.throws(TypeError, function() {
    fr.register(target, "x", 1);
});
assert.throws(TypeError, function() {
    fr.register(target, "x", Symbol.for("token"));
});
assert.throws(TypeError, function() {
    fr.register();
});

const fn = function() {};
const arrow = () => 1;
const sym = Symbol("target");
fr.register(fn, "fn");
fr.register(arrow, "arrow");
fr.register(sym, "sym");
fr.register(fn, "fn-token", fn);
assert.sameValue(fr.unregister(fn), true);
assert.sameValue(fr.unregister(fn), false);
