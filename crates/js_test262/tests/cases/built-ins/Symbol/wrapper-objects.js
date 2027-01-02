/*---
description: Symbol wrapper objects preserve symbol identity, description, and @@toPrimitive
---*/
const sym = Symbol("x");
const w = Object(sym);

assert.sameValue(typeof sym, "symbol");
assert.sameValue(typeof w, "object");
assert.sameValue(w instanceof Symbol, true);
assert.sameValue(w instanceof Object, true);
assert.sameValue(Object.getPrototypeOf(w), Symbol.prototype);

assert.sameValue(w.valueOf(), sym);
assert.sameValue(w.toString(), "Symbol(x)");
assert.sameValue(w.description, "x");
assert.sameValue(sym.description, "x");
assert.sameValue(String(sym), "Symbol(x)");
assert.sameValue(Symbol.prototype.valueOf.call(w), sym);
assert.sameValue(Symbol.prototype.toString.call(w), "Symbol(x)");

assert.sameValue(typeof w[Symbol.toPrimitive], "function");
assert.sameValue(w[Symbol.toPrimitive]("default"), sym);
assert.sameValue(w[Symbol.toPrimitive]("number"), sym);
assert.sameValue(w[Symbol.toPrimitive]("string"), sym);
assert.sameValue(Symbol.prototype[Symbol.toPrimitive].call(sym), sym);
assert.sameValue(w == sym, true);
assert.sameValue(w === sym, false);

const empty = Object(Symbol());
assert.sameValue(empty.description, undefined);
assert.sameValue(empty.toString(), "Symbol()");
assert.notSameValue(Symbol("x"), Symbol("x"));

assert.throws(TypeError, () => new Symbol("x"));
assert.throws(TypeError, () => Symbol.prototype.valueOf.call({}));
assert.throws(TypeError, () => Symbol.prototype.toString.call({}));
assert.throws(TypeError, () => w + "");
assert.throws(TypeError, () => Number(w));
