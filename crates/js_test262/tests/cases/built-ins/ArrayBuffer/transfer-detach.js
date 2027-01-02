/*---
description: ArrayBuffer transfer and transferToFixedLength detach sources and preserve data
features: [ArrayBuffer, resizable-arraybuffer, TypedArray, DataView]
---*/
const ab = new ArrayBuffer(8, { maxByteLength: 16 });
new Uint8Array(ab).set([1, 2, 3, 4, 5, 6, 7, 8]);
const transferred = ab.transfer(4);
assert.sameValue(ab.byteLength, 0);
assert.sameValue(ab.detached, true);
assert.sameValue(ab.maxByteLength, 0);
assert.sameValue(ab.resizable, true);
assert.sameValue(transferred.byteLength, 4);
assert.sameValue(transferred.detached, false);
assert.sameValue(transferred.resizable, true);
assert.sameValue(transferred.maxByteLength, 16);
assert.sameValue(Array.from(new Uint8Array(transferred)).join(","), "1,2,3,4");

assert.throws(TypeError, function() {
    new Uint8Array(ab);
});
assert.throws(TypeError, function() {
    new DataView(ab);
});
assert.throws(TypeError, function() {
    ab.slice(0);
});
assert.throws(TypeError, function() {
    ab.resize(2);
});

const fixedGrow = new ArrayBuffer(2);
new Uint8Array(fixedGrow).set([9, 8]);
const fixedCopy = fixedGrow.transferToFixedLength(5);
assert.sameValue(fixedGrow.detached, true);
assert.sameValue(fixedCopy.byteLength, 5);
assert.sameValue(fixedCopy.resizable, false);
assert.sameValue(fixedCopy.maxByteLength, 5);
assert.sameValue(Array.from(new Uint8Array(fixedCopy)).join(","), "9,8,0,0,0");

const fixedTransfer = new ArrayBuffer(2);
new Uint8Array(fixedTransfer).set([7, 6]);
const fixedResult = fixedTransfer.transfer(4);
assert.sameValue(fixedResult.byteLength, 4);
assert.sameValue(fixedResult.resizable, false);
assert.sameValue(fixedResult.maxByteLength, 4);
assert.sameValue(Array.from(new Uint8Array(fixedResult)).join(","), "7,6,0,0");

const ab2 = new ArrayBuffer(4, { maxByteLength: 8 });
new Uint8Array(ab2).set([10, 11, 12, 13]);
const t2 = ab2.transfer();
assert.sameValue(ab2.detached, true);
assert.sameValue(t2.byteLength, 4);
assert.sameValue(t2.resizable, true);
assert.sameValue(t2.maxByteLength, 8);
assert.sameValue(Array.from(new Uint8Array(t2)).join(","), "10,11,12,13");

const rg = new ArrayBuffer(4, { maxByteLength: 8 });
new Uint8Array(rg).set([1, 2, 3, 4]);
const rtf = rg.transferToFixedLength(6);
assert.sameValue(rg.detached, true);
assert.sameValue(rtf.byteLength, 6);
assert.sameValue(rtf.resizable, false);
assert.sameValue(rtf.maxByteLength, 6);
assert.sameValue(Array.from(new Uint8Array(rtf)).join(","), "1,2,3,4,0,0");

assert.throws(RangeError, function() {
    new ArrayBuffer(4, { maxByteLength: 8 }).transfer(10);
});

const b3 = new ArrayBuffer(4);
const ta3 = new Uint8Array(b3);
const dv3 = new DataView(b3);
b3.transfer();
assert.sameValue(ta3.length, 0);
assert.sameValue(ta3.byteLength, 0);
assert.sameValue(ta3.byteOffset, 0);
assert.sameValue(ta3[0], undefined);
assert.sameValue(dv3.byteLength, 0);
assert.sameValue(dv3.byteOffset, 0);
assert.throws(TypeError, function() {
    ta3.slice();
});
assert.throws(TypeError, function() {
    dv3.getUint8(0);
});
