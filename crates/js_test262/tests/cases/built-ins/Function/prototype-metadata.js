/*---
description: Function name, length, prototype, and constructability metadata
---*/
function f(a, b) {}
const arrow = (x) => x;
const obj = {
    m(a) {},
    get g() { return 1; },
    set s(v) {}
};
async function af(a) {}
function* gf(a) {}
class C {
    constructor(a) {}
    m() {}
    static sm() {}
}
const bound = f.bind(null, 1);

assert.sameValue(f.name, "f");
assert.sameValue(arrow.name, "arrow");
assert.sameValue(obj.m.name, "m");
assert.sameValue(af.name, "af");
assert.sameValue(gf.name, "gf");
assert.sameValue(C.name, "C");
assert.sameValue(bound.name, "bound f");

assert.sameValue(f.length, 2);
assert.sameValue(arrow.length, 1);
assert.sameValue(obj.m.length, 1);
assert.sameValue(af.length, 1);
assert.sameValue(gf.length, 1);
assert.sameValue(C.length, 1);
assert.sameValue(bound.length, 1);

assert.sameValue(f.prototype !== undefined, true);
assert.sameValue(arrow.prototype, undefined);
assert.sameValue(obj.m.prototype, undefined);
assert.sameValue(af.prototype, undefined);
assert.sameValue(gf.prototype !== undefined, true);
assert.sameValue(C.prototype !== undefined, true);
assert.sameValue(bound.prototype, undefined);
assert.sameValue(Object.getOwnPropertyDescriptor(f, "prototype").writable, true);
assert.sameValue(Object.getOwnPropertyDescriptor(arrow, "prototype"), undefined);
assert.sameValue(Object.getOwnPropertyDescriptor(bound, "prototype"), undefined);

assert.throws(TypeError, () => new arrow());
assert.throws(TypeError, () => new obj.m());
assert.throws(TypeError, () => new af());
assert.sameValue(new bound() instanceof f, true);
assert.sameValue(new C() instanceof C, true);
