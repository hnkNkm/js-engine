/*---
description: Computed property access on Number, Boolean, Symbol, and BigInt primitives matches dot access and preserves receivers
features: [BigInt, Symbol]
---*/
// Number
assert.sameValue((133)["toString"](), "133");
assert.sameValue((133)["toString"](), (133).toString());
assert.sameValue((133)["toString"], (133).toString);
assert.sameValue((133)["toString"], Number.prototype.toString);
assert.sameValue((1.5)["toFixed"](1), "1.5");
assert.sameValue((1.5)["toFixed"](2), (1.5).toFixed(2));
assert.sameValue((255)["toString"](16), "ff");
assert.sameValue((133)["missing"], undefined);

// Boolean
assert.sameValue(true["valueOf"](), true);
assert.sameValue(false["toString"](), "false");
assert.sameValue(true["valueOf"], true.valueOf);
assert.sameValue(true["valueOf"], Boolean.prototype.valueOf);
assert.sameValue(true["toString"], Boolean.prototype.toString);
assert.sameValue(true["missing"], undefined);

// Symbol
const sym = Symbol("hi");
assert.sameValue(sym["description"], "hi");
assert.sameValue(sym["description"], sym.description);
assert.sameValue(Symbol()["description"], undefined);
assert.sameValue(sym["toString"](), "Symbol(hi)");
assert.sameValue(sym["toString"](), sym.toString());
assert.sameValue(sym["valueOf"](), sym);
assert.sameValue(sym["valueOf"], Symbol.prototype.valueOf);

// BigInt
assert.sameValue((42n)["toString"](), "42");
assert.sameValue((42n)["toString"](), (42n).toString());
assert.sameValue((42n)["toString"](16), "2a");
assert.sameValue((42n)["valueOf"](), 42n);
assert.sameValue((42n)["toString"], (42n).toString);
assert.sameValue((42n)["toString"], BigInt.prototype.toString);
assert.sameValue((42n)["missing"], undefined);

// Prototype getter receives the primitive receiver through computed access.
Object.defineProperty(Number.prototype, "selfValue", {
    get() {
        "use strict";
        return typeof this + ":" + this;
    },
    configurable: true,
});
assert.sameValue((21)["selfValue"], "number:21");
assert.sameValue((21)["selfValue"], (21).selfValue);
delete Number.prototype.selfValue;

Object.defineProperty(Boolean.prototype, "selfValue", {
    get() {
        "use strict";
        return typeof this + ":" + this;
    },
    configurable: true,
});
assert.sameValue(false["selfValue"], "boolean:false");
assert.sameValue(false["selfValue"], false.selfValue);
delete Boolean.prototype.selfValue;

// Nullish receivers throw TypeError for computed access just like dot access.
assert.throws(TypeError, () => null["x"]);
assert.throws(TypeError, () => undefined["toString"]);
assert.throws(TypeError, () => null[Symbol.iterator]);
assert.throws(TypeError, () => undefined[0]);
