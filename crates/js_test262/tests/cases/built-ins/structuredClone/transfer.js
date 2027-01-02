/*---
description: structuredClone transfers ArrayBuffers without copying and detaches sources
features: [ArrayBuffer, TypedArray, DataView, structuredClone]
---*/
const buf = new ArrayBuffer(16);
const i32 = new Int32Array(buf);
const u8 = new Uint8Array(buf);
const dv = new DataView(buf);
i32[0] = 0x01020304;
u8[4] = 77;
const copy = structuredClone({ buf: buf, i32: i32, u8: u8, dv: dv }, { transfer: [buf] });
assert.sameValue(buf.byteLength, 0);
assert.sameValue(i32.length, 0);
assert.sameValue(i32.byteLength, 0);
assert.sameValue(dv.byteLength, 0);
assert.sameValue(ArrayBuffer.isView(i32), true);
assert.sameValue(copy.buf !== buf, true);
assert.sameValue(copy.buf.byteLength, 16);
assert.sameValue(copy.i32.length, 4);
assert.sameValue(copy.i32[0], 0x01020304);
assert.sameValue(copy.u8[4], 77);
assert.sameValue(copy.dv.getUint8(4), 77);
assert.sameValue(copy.i32.buffer, copy.buf);
assert.sameValue(copy.u8.buffer, copy.buf);
assert.sameValue(copy.dv.buffer, copy.buf);
copy.i32[0] = 9;
assert.sameValue(copy.u8[0], 9);

const dup = new ArrayBuffer(4);
assert.throws(TypeError, function () { structuredClone(dup, { transfer: [dup, dup] }); });
assert.throws(TypeError, function () { structuredClone({}, { transfer: [{}] }); });
assert.throws(TypeError, function () { structuredClone({}, { transfer: [new Uint8Array(2)] }); });
const detached = new ArrayBuffer(4);
structuredClone(1, { transfer: [detached] });
assert.sameValue(detached.byteLength, 0);
