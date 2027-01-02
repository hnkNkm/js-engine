/*---
description: in operator on functions and constructor receiver for static setters
---*/
function decl() {}
const arrow = () => {};
const obj = {
    m() {},
    get g() { return 1; },
    set s(v) {}
};
assert.sameValue("prototype" in decl, true);
assert.sameValue("prototype" in arrow, false);
assert.sameValue("prototype" in obj.m, false);
assert.sameValue("prototype" in Object.getOwnPropertyDescriptor(obj, "g").get, false);
assert.sameValue("prototype" in Object.getOwnPropertyDescriptor(obj, "s").set, false);
async function af() {}
function* gf() {}
class C {}
assert.sameValue("prototype" in af, false);
assert.sameValue("prototype" in gf, true);
assert.sameValue("prototype" in C, true);
const bound = decl.bind(null);
assert.sameValue("prototype" in bound, false);

class Base {
    static set v(x) { this.got = x; }
    static get v() { return this.got; }
}
class Sub extends Base {}
Sub.v = 42;
assert.sameValue(Sub.got, 42);
assert.sameValue(Base.got, undefined);
assert.sameValue(Sub.v, 42);
