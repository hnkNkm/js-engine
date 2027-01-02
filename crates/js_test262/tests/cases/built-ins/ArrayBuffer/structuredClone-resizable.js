/*---
description: structuredClone copies and transfers resizable ArrayBuffers
features: [ArrayBuffer, resizable-arraybuffer, TypedArray, structuredClone]
---*/
const ab = new ArrayBuffer(4, { maxByteLength: 12 });
new Uint8Array(ab).set([1, 2, 3, 4]);
const copy = structuredClone(ab);
assert.sameValue(copy !== ab, true);
assert.sameValue(copy.byteLength, 4);
assert.sameValue(copy.maxByteLength, 12);
assert.sameValue(copy.resizable, true);
assert.sameValue(Array.from(new Uint8Array(copy)).join(","), "1,2,3,4");
copy.resize(8);
assert.sameValue(copy.byteLength, 8);
assert.sameValue(new Uint8Array(copy)[7], 0);

const view = new Uint8Array(ab);
const cloned = structuredClone({ ab: ab, view: view }, { transfer: [ab] });
assert.sameValue(ab.detached, true);
assert.sameValue(ab.byteLength, 0);
assert.sameValue(view.length, 0);
assert.sameValue(cloned.ab.byteLength, 4);
assert.sameValue(cloned.ab.maxByteLength, 12);
assert.sameValue(cloned.ab.resizable, true);
assert.sameValue(cloned.view.length, 4);
assert.sameValue(cloned.view[0], 1);
assert.sameValue(cloned.view.buffer === cloned.ab, true);
cloned.view[1] = 9;
assert.sameValue(new Uint8Array(cloned.ab)[1], 9);

const detached = new ArrayBuffer(4);
detached.transfer();
assert.throws(TypeError, function() {
    structuredClone({}, { transfer: [detached] });
});
