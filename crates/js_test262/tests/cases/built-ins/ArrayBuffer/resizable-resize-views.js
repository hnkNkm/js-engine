/*---
description: Resizable ArrayBuffer resize semantics and view bounds
features: [ArrayBuffer, resizable-arraybuffer, TypedArray, DataView]
---*/
const ab = new ArrayBuffer(8, { maxByteLength: 16 });
assert.sameValue(ab.byteLength, 8);
assert.sameValue(ab.maxByteLength, 16);
assert.sameValue(ab.resizable, true);
assert.sameValue(ab.detached, false);

const tracking = new Uint8Array(ab);
const fixed = new Uint8Array(ab, 0, 4);
const dvAuto = new DataView(ab);
const dvFixed = new DataView(ab, 2, 4);
tracking[0] = 42;
assert.sameValue(tracking.length, 8);
assert.sameValue(tracking.byteLength, 8);
assert.sameValue(fixed.length, 4);
assert.sameValue(dvAuto.byteLength, 8);
assert.sameValue(dvFixed.byteLength, 4);

ab.resize(16);
assert.sameValue(ab.byteLength, 16);
assert.sameValue(tracking.length, 16);
assert.sameValue(tracking.byteLength, 16);
assert.sameValue(fixed.length, 4);
assert.sameValue(dvAuto.byteLength, 16);
assert.sameValue(dvFixed.byteLength, 4);
tracking[15] = 99;
assert.sameValue(tracking[0], 42);
assert.sameValue(tracking[15], 99);

const grow = new ArrayBuffer(2, { maxByteLength: 6 });
new Uint8Array(grow).set([1, 2]);
grow.resize(5);
assert.sameValue(Array.from(new Uint8Array(grow)).join(","), "1,2,0,0,0");

ab.resize(2);
assert.sameValue(ab.byteLength, 2);
assert.sameValue(tracking.length, 2);
assert.sameValue(tracking.byteLength, 2);
assert.sameValue(tracking[0], 42);
assert.sameValue(tracking[10], undefined);
assert.sameValue(fixed.length, 0);
assert.sameValue(fixed.byteLength, 0);
assert.sameValue(fixed.byteOffset, 0);
assert.sameValue(dvAuto.byteLength, 2);
assert.throws(TypeError, function() {
    fixed.slice();
});
assert.throws(TypeError, function() {
    return dvFixed.byteLength;
});

const nonResizable = new ArrayBuffer(4);
assert.sameValue(nonResizable.resizable, false);
assert.sameValue(nonResizable.maxByteLength, 4);
assert.sameValue(nonResizable.detached, false);
assert.throws(TypeError, function() {
    nonResizable.resize(2);
});
assert.throws(RangeError, function() {
    ab.resize(20);
});
assert.throws(RangeError, function() {
    ab.resize(-1);
});
assert.throws(RangeError, function() {
    new ArrayBuffer(4, { maxByteLength: 2 });
});
const nonObjectOptions = new ArrayBuffer(4, 5);
assert.sameValue(nonObjectOptions.resizable, false);
