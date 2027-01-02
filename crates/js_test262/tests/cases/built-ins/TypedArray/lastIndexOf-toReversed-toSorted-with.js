/*---
description: TypedArray.prototype lastIndexOf, toReversed, toSorted, and with
---*/
const kinds = [
    [Int8Array, [3, 1, 2]],
    [Uint8Array, [3, 1, 2]],
    [Uint8ClampedArray, [3, 1, 2]],
    [Int16Array, [3, 1, 2]],
    [Uint16Array, [3, 1, 2]],
    [Int32Array, [3, 1, 2]],
    [Uint32Array, [3, 1, 2]],
    [Float32Array, [3, 1, 2]],
    [Float64Array, [3, 1, 2]],
    [BigInt64Array, [3n, 1n, 2n]],
    [BigUint64Array, [3n, 1n, 2n]],
];
for (const [C, vals] of kinds) {
    const a = C.from(vals);
    const rev = a.toReversed();
    const sorted = a.toSorted();
    const w = a.with(-1, vals[0]);
    assert.sameValue(a instanceof C, true);
    assert.sameValue(rev instanceof C, true);
    assert.sameValue(sorted instanceof C, true);
    assert.sameValue(w instanceof C, true);
    assert.sameValue(a.join(","), vals.join(","));
    assert.sameValue(rev.join(","), "2,1,3");
    assert.sameValue(sorted.join(","), "1,2,3");
    assert.sameValue(w.join(","), "3,1,3");
}

const li = new Int32Array([1, 2, 1, 3]);
assert.sameValue(li.lastIndexOf(1), 2);
assert.sameValue(li.lastIndexOf(1, 1), 0);
assert.sameValue(li.lastIndexOf(1, 0), 0);
assert.sameValue(li.lastIndexOf(1, -2), 2);
assert.sameValue(li.lastIndexOf(1, -100), -1);
assert.sameValue(li.lastIndexOf(1, Infinity), 2);
assert.sameValue(li.lastIndexOf(1, -Infinity), -1);
assert.sameValue(li.lastIndexOf(1, NaN), 0);
assert.sameValue(li.lastIndexOf(9), -1);
assert.sameValue(new Float64Array([NaN, 1]).lastIndexOf(NaN), -1);
assert.sameValue(new BigInt64Array([1n, 2n, 1n]).lastIndexOf(1n), 2);
assert.sameValue(new Int32Array(0).lastIndexOf(1), -1);
assert.throws(TypeError, function() {
    Uint8Array.prototype.lastIndexOf.call({}, 1);
});

const fs = new Float64Array([NaN, 1, -0, 0]).toSorted();
assert.sameValue(fs.join(","), "0,0,1,NaN");
assert.sameValue(1 / fs[0], -Infinity);
assert.sameValue(1 / fs[1], Infinity);
assert.sameValue(new Int32Array([3, 1, 2]).toSorted(function(a, b) { return b - a; }).join(","), "3,2,1");
assert.sameValue(new Int32Array([3, 1, 2]).toSorted(function() { return 0; }).join(","), "3,1,2");
assert.sameValue(
    new BigInt64Array([3n, 1n, 2n]).toSorted(function(a, b) {
        return a < b ? 1 : a > b ? -1 : 0;
    }).join(","),
    "3,2,1"
);
assert.throws(TypeError, function() {
    new Int32Array([1]).toSorted(1);
});

const orig = new Int32Array([1, 2, 3]);
assert.sameValue(orig.with(-2, 9).join(","), "1,9,3");
assert.sameValue(orig.with(0, 7).join(","), "7,2,3");
assert.sameValue(orig.join(","), "1,2,3");
assert.throws(RangeError, function() { orig.with(3, 1); });
assert.throws(RangeError, function() { orig.with(-4, 1); });
assert.throws(TypeError, function() { new BigInt64Array([1n]).with(0, 1); });
assert.throws(TypeError, function() { Uint8Array.prototype.with.call([], 0, 1); });
