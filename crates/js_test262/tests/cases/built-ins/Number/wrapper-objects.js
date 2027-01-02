/*---
description: Number wrapper objects expose Number methods and coerce like primitive numbers
---*/
const n = new Number(2);
const o = Object(2);
const p = Number(2);

assert.sameValue(typeof n, "object");
assert.sameValue(n instanceof Number, true);
assert.sameValue(n instanceof Object, true);
assert.sameValue(Object.getPrototypeOf(n), Number.prototype);
assert.sameValue(typeof o, "object");
assert.sameValue(o instanceof Number, true);
assert.sameValue(Object.getPrototypeOf(o), Number.prototype);
assert.sameValue(o.valueOf(), 2);

assert.sameValue(n.valueOf(), 2);
assert.sameValue(n.toString(), "2");
assert.sameValue(n.toFixed(2), "2.00");
assert.sameValue(n.toExponential(1), "2.0e+0");
assert.sameValue(n.toPrecision(3), "2.00");
assert.sameValue(n.toLocaleString(), "2");
assert.sameValue(String(n), "2");
assert.sameValue(Number.prototype.valueOf.call(n), 2);
assert.sameValue(Number.prototype.toString.call(n), "2");

assert.sameValue(n + 1, 3);
assert.sameValue(n * 2, 4);
assert.sameValue(n + "x", "2x");
assert.sameValue(n == 2, true);
assert.sameValue(n === 2, false);
assert.sameValue(Number(n), 2);
assert.sameValue(+n, 2);

assert.sameValue(typeof p, "number");
assert.sameValue(p, 2);
assert.sameValue(p instanceof Number, false);
assert.sameValue(Number(2), 2);

const zero = new Number(0);
assert.sameValue(zero.valueOf(), 0);
assert.sameValue(1 / zero.valueOf(), Infinity);

assert.throws(TypeError, () => Number.prototype.valueOf.call({}));
assert.throws(TypeError, () => Number.prototype.toString.call(new Boolean(true)));
assert.throws(TypeError, () => Number.prototype.toFixed.call("2", 1));
