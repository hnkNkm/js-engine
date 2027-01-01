/*---
description: TypedArray views and DataView endianness
features: [TypedArray, DataView]
---*/
const clamped = new Uint8ClampedArray([-5, 128, 300]);
assert.sameValue(clamped.join(","), "0,128,255");

const buf = new ArrayBuffer(12);
const dv = new DataView(buf);
dv.setInt32(0, 0x01020304, false);
assert.sameValue(dv.getUint8(0), 1);
assert.sameValue(dv.getInt32(0, false), 0x01020304);
dv.setFloat64(4, 3.5, true);
assert.sameValue(dv.getFloat64(4, true), 3.5);
