/*---
description: structuredClone copies SharedArrayBuffer and rejects transferring it
features: [SharedArrayBuffer, TypedArray, structuredClone]
---*/
const sab = new SharedArrayBuffer(4, { maxByteLength: 8 });
new Uint8Array(sab).set([5, 6, 7, 8]);
const copy = structuredClone(sab);
assert.sameValue(copy !== sab, true);
assert.sameValue(copy.byteLength, 4);
assert.sameValue(copy.maxByteLength, 8);
assert.sameValue(copy.growable, true);
assert.sameValue(Array.from(new Uint8Array(copy)).join(","), "5,6,7,8");

const obj = { sab: sab, view: new Uint8Array(sab) };
const cloned = structuredClone(obj);
assert.sameValue(cloned.sab !== sab, true);
assert.sameValue(cloned.sab.byteLength, 4);
assert.sameValue(cloned.sab.growable, true);
assert.sameValue(cloned.view.buffer === cloned.sab, true);
assert.sameValue(cloned.view[0], 5);
assert.sameValue(cloned.view[3], 8);

assert.throws(TypeError, function() {
    structuredClone({}, { transfer: [new SharedArrayBuffer(4)] });
});

const withTransfer = structuredClone({ sab: sab }, { transfer: [] });
assert.sameValue(withTransfer.sab.byteLength, 4);
assert.sameValue(withTransfer.sab.growable, true);
assert.sameValue(Array.from(new Uint8Array(withTransfer.sab)).join(","), "5,6,7,8");
