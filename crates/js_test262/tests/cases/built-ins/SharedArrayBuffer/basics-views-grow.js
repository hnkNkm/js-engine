/*---
description: SharedArrayBuffer constructor, slice, grow, views, and type checks
features: [SharedArrayBuffer, TypedArray, DataView]
---*/
const sab = new SharedArrayBuffer(8);
assert.sameValue(sab.byteLength, 8);
assert.sameValue(sab.growable, false);
assert.sameValue(sab.maxByteLength, 8);
assert.sameValue(SharedArrayBuffer.prototype[Symbol.toStringTag], "SharedArrayBuffer");
assert.sameValue(Object.prototype.toString.call(sab), "[object SharedArrayBuffer]");

const ta = new Uint8Array(sab);
const dv = new DataView(sab);
ta[2] = 33;
dv.setUint8(5, 44);
assert.sameValue(ta.length, 8);
assert.sameValue(ta.buffer === sab, true);
assert.sameValue(ArrayBuffer.isView(ta), true);
assert.sameValue(ArrayBuffer.isView(dv), true);
assert.sameValue(ta[2], 33);
assert.sameValue(dv.getUint8(5), 44);

const slice = sab.slice(2, 5);
assert.sameValue(slice.byteLength, 3);
assert.sameValue(slice.growable, false);
assert.sameValue(slice.maxByteLength, 3);
assert.sameValue(new Uint8Array(slice)[0], 33);
assert.sameValue(Object.prototype.toString.call(slice), "[object SharedArrayBuffer]");

const grow = new SharedArrayBuffer(4, { maxByteLength: 8 });
assert.sameValue(grow.growable, true);
assert.sameValue(grow.byteLength, 4);
assert.sameValue(grow.maxByteLength, 8);
const growView = new Uint8Array(grow);
const growDv = new DataView(grow);
growView[0] = 7;
grow.grow(8);
assert.sameValue(grow.byteLength, 8);
assert.sameValue(growView.length, 8);
assert.sameValue(growView.byteLength, 8);
assert.sameValue(growView[0], 7);
assert.sameValue(growView[7], 0);
assert.sameValue(growDv.byteLength, 8);

const growSlice = grow.slice(1, 3);
assert.sameValue(growSlice.byteLength, 2);
assert.sameValue(growSlice.growable, false);
assert.sameValue(growSlice.maxByteLength, 2);

assert.throws(RangeError, function() {
    grow.grow(2);
});
assert.throws(RangeError, function() {
    grow.grow(9);
});
assert.throws(TypeError, function() {
    new SharedArrayBuffer(4).grow(4);
});
assert.throws(TypeError, function() {
    SharedArrayBuffer(4);
});
assert.throws(TypeError, function() {
    Object.getOwnPropertyDescriptor(ArrayBuffer.prototype, "byteLength").get.call(sab);
});
assert.throws(TypeError, function() {
    Object.getOwnPropertyDescriptor(SharedArrayBuffer.prototype, "byteLength").get.call(new ArrayBuffer(4));
});
assert.sameValue(SharedArrayBuffer.prototype !== ArrayBuffer.prototype, true);
