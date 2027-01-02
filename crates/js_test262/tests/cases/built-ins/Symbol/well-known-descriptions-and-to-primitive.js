/*---
description: Well-known symbol descriptions, custom/registered symbols, and @@toPrimitive hint handling match the spec
features: [Symbol]
---*/
const wellKnown = [
    ["iterator", Symbol.iterator],
    ["asyncIterator", Symbol.asyncIterator],
    ["match", Symbol.match],
    ["matchAll", Symbol.matchAll],
    ["replace", Symbol.replace],
    ["search", Symbol.search],
    ["split", Symbol.split],
    ["hasInstance", Symbol.hasInstance],
    ["isConcatSpreadable", Symbol.isConcatSpreadable],
    ["species", Symbol.species],
    ["toPrimitive", Symbol.toPrimitive],
    ["toStringTag", Symbol.toStringTag],
    ["unscopables", Symbol.unscopables],
];
for (const [name, sym] of wellKnown) {
    const description = "Symbol." + name;
    const string = "Symbol(" + description + ")";
    assert.sameValue(sym.description, description);
    assert.sameValue(sym.toString(), string);
    assert.sameValue(String(sym), string);
    assert.sameValue(Object(sym).description, description);
    assert.sameValue(Object(sym).toString(), string);
}

// Custom, empty, registered, and argument-coerced symbols keep their own descriptions.
const custom = Symbol("x");
assert.sameValue(custom.description, "x");
assert.sameValue(custom.toString(), "Symbol(x)");
assert.sameValue(String(custom), "Symbol(x)");
assert.sameValue(Object(custom).description, "x");
const empty = Symbol();
assert.sameValue(empty.description, undefined);
assert.sameValue(empty.toString(), "Symbol()");
assert.sameValue(String(empty), "Symbol()");
assert.sameValue(Object(empty).description, undefined);
const reg = Symbol.for("reg");
assert.sameValue(reg.description, "reg");
assert.sameValue(reg.toString(), "Symbol(reg)");
assert.sameValue(String(reg), "Symbol(reg)");
assert.sameValue(Symbol.keyFor(reg), "reg");
assert.sameValue(Symbol.keyFor(custom), undefined);
assert.sameValue(Symbol.for("").description, "");
assert.sameValue(Symbol.for("").toString(), "Symbol()");
assert.sameValue(Symbol.keyFor(Symbol.for("")), "");
assert.sameValue(Symbol.for().description, "undefined");
assert.sameValue(Symbol.for().toString(), "Symbol(undefined)");

// @@toPrimitive ignores the hint and returns the symbol for primitives and wrappers.
const s = Symbol("x");
const w = Object(s);
for (const hint of ["string", "number", "default", "bad", undefined, null, 123, {}, Symbol("hint")]) {
    assert.sameValue(s[Symbol.toPrimitive](hint), s);
    assert.sameValue(w[Symbol.toPrimitive](hint), s);
}
const badHint = {
    toString() {
        throw new Error("hint must not be coerced");
    },
};
assert.sameValue(s[Symbol.toPrimitive](badHint), s);
assert.sameValue(w[Symbol.toPrimitive](badHint), s);
assert.sameValue(Symbol.prototype[Symbol.toPrimitive].call(w), s);
assert.sameValue(Symbol.prototype[Symbol.toPrimitive].name, "[Symbol.toPrimitive]");
assert.sameValue(Symbol.prototype[Symbol.toPrimitive].length, 1);

// String() special-cases symbol primitives; implicit symbol coercion throws TypeError.
assert.sameValue(String(s), "Symbol(x)");
assert.throws(TypeError, () => String(w));
assert.throws(TypeError, () => `${s}`);
assert.throws(TypeError, () => `${w}`);
assert.throws(TypeError, () => s + "");
assert.throws(TypeError, () => w + "");
assert.throws(TypeError, () => "" + s);
assert.throws(TypeError, () => +s);
assert.throws(TypeError, () => Number(s));
assert.throws(TypeError, () => [s].join());
assert.throws(TypeError, () => String.raw`${s}`);
assert.throws(TypeError, () => new String(s));
assert.throws(TypeError, () => Symbol.prototype[Symbol.toPrimitive].call({}));
assert.throws(TypeError, () => Symbol.prototype[Symbol.toPrimitive].call("x"));
assert.throws(TypeError, () => Symbol.prototype.description.call({}));
assert.sameValue(w.toString(), "Symbol(x)");
assert.sameValue(w.description, "x");
assert.sameValue(Object.prototype.toString.call(w), "[object Symbol]");
