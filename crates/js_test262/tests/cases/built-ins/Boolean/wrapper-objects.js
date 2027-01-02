/*---
description: Boolean wrapper objects are truthy while valueOf returns the primitive boolean
---*/
const bf = new Boolean(false);
const bt = Object(true);
const bp = Boolean(false);

assert.sameValue(typeof bf, "object");
assert.sameValue(bf instanceof Boolean, true);
assert.sameValue(bf instanceof Object, true);
assert.sameValue(Object.getPrototypeOf(bf), Boolean.prototype);
assert.sameValue(Object.getPrototypeOf(bt), Boolean.prototype);

assert.sameValue(bf.valueOf(), false);
assert.sameValue(bf.toString(), "false");
assert.sameValue(String(bf), "false");
assert.sameValue(bt.valueOf(), true);
assert.sameValue(bt.toString(), "true");
assert.sameValue(Boolean.prototype.valueOf.call(bf), false);
assert.sameValue(Boolean.prototype.toString.call(bt), "true");

assert.sameValue(!!bf, true);
assert.sameValue(bf ? "truthy" : "falsy", "truthy");
assert.sameValue(Boolean(bf), true);
assert.sameValue(bf == false, true);
assert.sameValue(bf === false, false);
assert.sameValue(bt == true, true);
assert.sameValue(bt === true, false);
assert.sameValue(bf + 1, 1);
assert.sameValue(bt + 1, 2);
assert.sameValue(bf + "x", "falsex");

assert.sameValue(typeof bp, "boolean");
assert.sameValue(bp, false);
assert.sameValue(bp instanceof Boolean, false);
assert.sameValue(Boolean(false), false);
assert.sameValue(Boolean("x"), true);

assert.throws(TypeError, () => Boolean.prototype.valueOf.call({}));
assert.throws(TypeError, () => Boolean.prototype.toString.call(new Number(1)));
