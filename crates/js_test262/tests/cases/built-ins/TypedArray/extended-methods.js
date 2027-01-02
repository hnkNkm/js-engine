/*---
description: TypedArray reduce/filter/sort/search/copyWithin/at/iterators/toString and BigInt arrays
features: [TypedArray, BigInt]
---*/
assert.sameValue(new Int32Array([1, 2, 3, 4]).reduce(function (a, b) { return a + b; }, 0), 10);
assert.sameValue(new Int32Array([1, 2, 3, 4]).reduce(function (a, b) { return a + b; }), 10);
assert.sameValue(new Int32Array([1, 2, 3, 4]).reduceRight(function (a, b) { return a - b; }), -2);
assert.sameValue(new Int32Array([1, 2, 3, 4]).reduceRight(function (a, b) { return a - b; }, 10), 0);
assert.throws(TypeError, function () {
    new Int32Array(0).reduce(function (a, b) { return a + b; });
});

const filtered = new Uint8Array([1, 2, 3, 4, 5]).filter(function (x) { return x % 2 === 1; });
assert.sameValue(filtered instanceof Uint8Array, true);
assert.sameValue(filtered.join(","), "1,3,5");

assert.sameValue(new Int32Array([10, 2, 1, 20]).sort().join(","), "1,2,10,20");
assert.sameValue(new Int32Array([1, 3, 2]).sort(function (a, b) { return b - a; }).join(","), "3,2,1");
assert.sameValue(
    new Float64Array([NaN, 1, -Infinity, Infinity, 0]).sort().join(","),
    "-Infinity,0,1,Infinity,NaN"
);

assert.sameValue(new Int32Array([2, 4, 6]).every(function (x) { return x % 2 === 0; }), true);
assert.sameValue(new Int32Array([1, 3, 4]).some(function (x) { return x % 2 === 0; }), true);
assert.sameValue(new Int32Array([5, 6, 7, 8]).find(function (x) { return x > 6; }), 7);
assert.sameValue(new Int32Array([5, 6, 7, 8]).findIndex(function (x) { return x > 6; }), 2);
assert.sameValue(new Int32Array([5, 6, 7, 8]).findLast(function (x) { return x < 8; }), 7);
assert.sameValue(new Int32Array([5, 6, 7, 8]).findLastIndex(function (x) { return x < 8; }), 2);

assert.sameValue(new Int32Array([1, 2, 3, 4, 5]).copyWithin(0, 2, 4).join(","), "3,4,3,4,5");
assert.sameValue(new Int32Array([10, 20, 30]).at(-1), 30);
assert.sameValue(new Int32Array([10]).at(5), undefined);
assert.sameValue(new Int32Array([1, 2, 3, 4]).slice(-2).join(","), "3,4");
assert.sameValue(new Int32Array([1, 2, 3, 4]).fill(9, -2).join(","), "1,2,9,9");

const ta = new Int32Array([7, 8, 9]);
assert.sameValue([...ta.keys()].join(","), "0,1,2");
assert.sameValue([...ta.values()].join(","), "7,8,9");
assert.sameValue(
    [...ta.entries()].map(function (e) { return e.join(":"); }).join(","),
    "0:7,1:8,2:9"
);
assert.sameValue(new Uint8Array([1, 2, 3]).toString(), "1,2,3");

assert.sameValue(new BigInt64Array([3n, 1n, 2n]).sort().join(","), "1,2,3");
assert.sameValue(new BigInt64Array([1n, 2n, 3n, 4n]).reduce(function (a, b) { return a + b; }, 0n), 10n);
assert.sameValue(new BigInt64Array([1n, 2n, 3n]).reduceRight(function (a, b) { return a - b; }), 0n);
assert.sameValue(new BigUint64Array([1n, 2n, 3n, 4n]).filter(function (x) { return x % 2n === 0n; }).join(","), "2,4");
assert.sameValue(new BigInt64Array([2n, 4n]).every(function (x) { return x % 2n === 0n; }), true);
assert.sameValue(new BigInt64Array([1n, 5n, 9n]).find(function (x) { return x > 5n; }), 9n);
assert.sameValue([...new BigInt64Array([1n, 2n]).keys()].join(","), "0,1");

assert.sameValue(ArrayBuffer.isView(new Int32Array(1)), true);
assert.sameValue(ArrayBuffer.isView(new DataView(new ArrayBuffer(4))), true);
assert.sameValue(ArrayBuffer.isView([]), false);
