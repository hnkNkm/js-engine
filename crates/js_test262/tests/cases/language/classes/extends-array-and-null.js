/*---
description: Class extends Array and extends null preserve prototype chains, instances, methods, and species
features: [class, class-fields-public, Symbol.species]
---*/
class A extends Array {
    sum() {
        return this.reduce((a, b) => a + b, 0);
    }
}
const a = new A(1, 2, 3);
assert.sameValue(a instanceof A, true);
assert.sameValue(a instanceof Array, true);
assert.sameValue(Array.isArray(a), true);
assert.sameValue(Object.getPrototypeOf(a), A.prototype);
assert.sameValue(Object.getPrototypeOf(A.prototype), Array.prototype);
assert.sameValue(A.prototype.constructor, A);
assert.sameValue(a.constructor, A);
assert.sameValue(a.length, 3);
assert.sameValue(a[0], 1);
assert.sameValue(a[2], 3);
assert.sameValue(a.sum(), 6);
assert.sameValue(typeof a.map, "function");
const mapped = a.map((x) => x * 2);
assert.sameValue(mapped instanceof A, true);
assert.sameValue(Array.isArray(mapped), true);
assert.sameValue(mapped.join(","), "2,4,6");

class B extends Array {
    static get [Symbol.species]() {
        return Array;
    }
}
const b = new B(1, 2, 3);
const sliced = b.slice(1);
assert.sameValue(sliced instanceof B, false);
assert.sameValue(sliced instanceof Array, true);
assert.sameValue(sliced.join(","), "2,3");

class N extends null {
    constructor() {
        return Object.create(new.target.prototype);
    }
    method() {
        return 42;
    }
}
assert.sameValue(Object.getPrototypeOf(N.prototype), null);
assert.sameValue(N.prototype.constructor, N);
assert.sameValue(Object.getPrototypeOf(N), Function.prototype);
const n = new N();
assert.sameValue(n instanceof N, true);
assert.sameValue(Object.getPrototypeOf(n), N.prototype);
assert.sameValue(n.constructor, N);
assert.sameValue(n.method(), 42);

class M extends null {}
assert.throws(TypeError, () => new M());
