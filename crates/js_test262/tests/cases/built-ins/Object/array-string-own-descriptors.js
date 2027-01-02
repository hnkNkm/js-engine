/*---
description: Own property descriptors for array indices, array length, and string indices
---*/
const arr = [1, 2];
const d0 = Object.getOwnPropertyDescriptor(arr, "0");
assert.sameValue(d0.value, 1);
assert.sameValue(d0.writable, true);
assert.sameValue(d0.enumerable, true);
assert.sameValue(d0.configurable, true);
const dl = Object.getOwnPropertyDescriptor(arr, "length");
assert.sameValue(dl.value, 2);
assert.sameValue(dl.writable, true);
assert.sameValue(dl.enumerable, false);
assert.sameValue(dl.configurable, false);

const strObj = Object("abc");
const s0 = Object.getOwnPropertyDescriptor(strObj, "0");
assert.sameValue(s0.value, "a");
assert.sameValue(s0.writable, false);
assert.sameValue(s0.enumerable, true);
assert.sameValue(s0.configurable, false);
const sl = Object.getOwnPropertyDescriptor(strObj, "length");
assert.sameValue(sl.value, 3);
assert.sameValue(sl.writable, false);
assert.sameValue(sl.enumerable, false);
assert.sameValue(sl.configurable, false);
const prim0 = Object.getOwnPropertyDescriptor("abc", "0");
assert.sameValue(prim0.value, "a");
assert.sameValue(prim0.enumerable, true);
