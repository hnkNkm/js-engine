/*---
description: Unicode ID_Start and ID_Continue characters work in identifiers
---*/
const café = 1;
const π = 2;
const Ж = 3;
const مرحبا = 4;
const नमस्ते = 5;
const 变量 = 6;
const 日本語 = 7;
const \u{1D49C} = 8;
assert.sameValue(café, 1);
assert.sameValue(π, 2);
assert.sameValue(Ж, 3);
assert.sameValue(مرحبا, 4);
assert.sameValue(नमस्ते, 5);
assert.sameValue(变量, 6);
assert.sameValue(日本語, 7);
assert.sameValue(\u{1D49C}, 8);
assert.sameValue(café + π + Ж + مرحبا + नमस्ते + 变量 + 日本語 + \u{1D49C}, 36);
const café2 = café + 1;
assert.sameValue(café2, 2);
