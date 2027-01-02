/*---
description: String wrapper valueOf/toString and prototype methods preserve units and reject invalid receivers
---*/
const HI = "\uD801";
const LO = "\uDC00";
const S = "a" + HI + "b" + LO;
const W = new String(S);

assert.sameValue(String.prototype.valueOf.call(W), S);
assert.sameValue(String.prototype.toString.call(W), S);
assert.sameValue(W.valueOf(), S);
assert.sameValue(W.toString(), S);
assert.sameValue(W.charAt(1), HI);
assert.sameValue(W.charCodeAt(1), 0xD801);
assert.sameValue(W.slice(1, 2), HI);
assert.sameValue(W.indexOf(HI), 1);
assert.sameValue(W.includes(LO), true);
assert.sameValue(W.startsWith("a" + HI), true);
assert.sameValue(W.endsWith(LO), true);
assert.sameValue(W.at(1), HI);
assert.sameValue(String.prototype[Symbol.iterator].call(W).next().value, "a");
assert.sameValue(String.raw({ raw: [HI, LO] }, W), HI + S + LO);

function errName(fn) {
    try {
        fn();
        return "ok";
    } catch (e) {
        return e.name;
    }
}
assert.sameValue(errName(() => String.prototype.valueOf.call({})), "TypeError");
assert.sameValue(errName(() => String.prototype.toString.call(5)), "TypeError");
assert.sameValue(errName(() => String.prototype.toString.call(null)), "TypeError");
assert.sameValue(errName(() => String.prototype.charAt.call(null, 0)), "TypeError");
assert.sameValue(errName(() => String.prototype.slice.call(undefined, 0)), "TypeError");
assert.sameValue(errName(() => String.prototype.indexOf.call(null, "a")), "TypeError");

assert.sameValue(String.prototype.charAt.call({ toString() { return "x" + HI; } }, 1), HI);
assert.sameValue(String.prototype.indexOf.call({ toString() { return "x" + HI; } }, HI), 1);
assert.sameValue(String.raw({ raw: ["a", "b"] }, { toString() { return HI; } }), "a" + HI + "b");
const override = new String("xx");
override.toString = () => HI;
assert.sameValue(String.prototype.charAt.call(override, 0), HI);
