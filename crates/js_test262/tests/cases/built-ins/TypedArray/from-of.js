/*---
description: TypedArray static from and of across kinds, conversions, and constructors
---*/
assert.sameValue(typeof Uint8Array.from, "function");
assert.sameValue(typeof Uint8Array.of, "function");
assert.sameValue(Uint8Array.from.length, 1);
assert.sameValue(Uint8Array.of.length, 0);
assert.sameValue(typeof Object.getPrototypeOf(Uint8Array).from, "function");

const kinds = [
    [Int8Array, [-2, 1, 3]],
    [Uint8Array, [2, 1, 3]],
    [Uint8ClampedArray, [2, 1, 3]],
    [Int16Array, [-2, 1, 3]],
    [Uint16Array, [2, 1, 3]],
    [Int32Array, [-2, 1, 3]],
    [Uint32Array, [2, 1, 3]],
    [Float32Array, [2, 1, 3]],
    [Float64Array, [2, 1, 3]],
    [BigInt64Array, [2n, 1n, 3n]],
    [BigUint64Array, [2n, 1n, 3n]],
];
for (const [C, vals] of kinds) {
    const a = C.from(vals);
    const b = C.of(...vals);
    assert.sameValue(a instanceof C, true);
    assert.sameValue(b instanceof C, true);
    assert.sameValue(a.join(","), vals.join(","));
    assert.sameValue(b.join(","), vals.join(","));
    const mapped = C.from(vals, function(v, i) {
        return vals[vals.length - 1 - i];
    });
    assert.sameValue(mapped.join(","), vals.slice().reverse().join(","));
}

assert.sameValue(Uint8Array.from("12").join(","), "1,2");
assert.sameValue(Int32Array.from("123").join(","), "1,2,3");
assert.sameValue(
    Uint8Array.from([1, 2], function(v, i) { return v + i + this.base; }, { base: 10 }).join(","),
    "11,13"
);
assert.sameValue(Uint8Array.from(new Set([4, 5])).join(","), "4,5");
assert.sameValue(Uint8Array.from((function*() { yield 6; yield 7; })()).join(","), "6,7");
assert.sameValue(Uint8Array.from({ length: "2", 0: 1, 1: 2 }).join(","), "1,2");
assert.sameValue(Uint8Array.from(5).join(","), "");
assert.sameValue(Uint8ClampedArray.from([300, -1, 1.5, 2.5]).join(","), "255,0,2,2");
assert.sameValue(Float64Array.from({ length: 2, 0: "3.5", 1: null }).join(","), "3.5,0");
assert.sameValue(Uint8Array.of("2", { valueOf() { return 3; } }).join(","), "2,3");
assert.sameValue(Uint8Array.of().length, 0);
assert.sameValue(BigInt64Array.from(["3", true]).join(","), "3,1");
assert.sameValue(BigUint64Array.of(-1n).join(","), "18446744073709551615");

assert.throws(TypeError, function() { BigInt64Array.from([1]); });
assert.throws(TypeError, function() { BigInt64Array.of(1); });
assert.throws(TypeError, function() { Uint8Array.of(1n); });
assert.throws(TypeError, function() { Uint8Array.of(Symbol()); });
assert.throws(TypeError, function() { Uint8Array.from(null); });
assert.throws(TypeError, function() { Uint8Array.from(undefined); });
assert.throws(TypeError, function() { Uint8Array.from([1], 2); });
assert.throws(TypeError, function() { Uint8Array.from.call({}, [1, 2]); });
assert.throws(TypeError, function() {
    Uint8Array.from.call(function() { return {}; }, [1, 2]);
});

let seen = -1;
function C(n) {
    seen = n;
    return new Uint8Array(n);
}
assert.sameValue(Uint8Array.from.call(C, [7, 8]).join(","), "7,8");
assert.sameValue(seen, 2);
assert.sameValue(Uint8Array.of.call(C, 7, 8).join(","), "7,8");
assert.sameValue(seen, 2);

class X extends Uint8Array {}
const sub = X.from([1, 2]);
assert.sameValue(sub instanceof X, true);
assert.sameValue(sub instanceof Uint8Array, true);
assert.sameValue(sub.join(","), "1,2");
const subOf = X.of(3, 4);
assert.sameValue(subOf instanceof X, true);
assert.sameValue(subOf.join(","), "3,4");
