/*---
description: Computed Symbol and well-known symbol keys resolve on primitives with correct receivers and dot parity
features: [Symbol]
---*/
const incKey = Symbol("inc");
Object.defineProperty(Number.prototype, incKey, {
    value: function () {
        "use strict";
        return typeof this + ":" + (this + 1);
    },
    configurable: true,
});
assert.sameValue((41)[incKey](), "number:42");
assert.sameValue(Number.prototype[incKey], (41).constructor.prototype[incKey]);
assert.sameValue((41)[incKey], (41).constructor.prototype[incKey]);
delete Number.prototype[incKey];

const selfKey = Symbol("self");
Object.defineProperty(String.prototype, selfKey, {
    get: function () {
        "use strict";
        return typeof this + ":" + this;
    },
    configurable: true,
});
assert.sameValue("xy"[selfKey], "string:xy");
delete String.prototype[selfKey];

const boolKey = Symbol("bool");
Object.defineProperty(Boolean.prototype, boolKey, {
    get: function () {
        "use strict";
        return typeof this + ":" + this;
    },
    configurable: true,
});
assert.sameValue(true[boolKey], "boolean:true");
delete Boolean.prototype[boolKey];

// Well-known symbol keys on primitives.
assert.sameValue("ab"[Symbol.iterator], String.prototype[Symbol.iterator]);
assert.sameValue("ab"[Symbol.iterator]().next().value, "a");
assert.sameValue([..."ab"].join(""), "ab");
assert.sameValue((1)[Symbol.iterator], undefined);
assert.sameValue(typeof Symbol.prototype[Symbol.toPrimitive], "function");
assert.sameValue(typeof Symbol("x")[Symbol.toPrimitive], "function");
const primSym = Symbol("x");
assert.sameValue(primSym[Symbol.toPrimitive]("number"), primSym);
assert.sameValue(primSym[Symbol.toPrimitive]("default"), primSym);
assert.sameValue(Symbol("x")[Symbol.toStringTag], "Symbol");
assert.sameValue(
    Symbol("x")[Symbol.toStringTag],
    Symbol.prototype[Symbol.toStringTag]
);
assert.sameValue(Symbol("x").toStringTag, undefined);
assert.sameValue("x"[Symbol.toStringTag], undefined);

// A computed symbol key and an equivalent local symbol variable resolve identically.
const tag = Symbol("tag");
const holder = { [tag]: 7 };
assert.sameValue(holder[tag], 7);
assert.sameValue(holder[Symbol("tag")], undefined);
