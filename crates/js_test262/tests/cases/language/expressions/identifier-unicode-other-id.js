/*---
description: Other_ID_Start/Continue, ZWNJ/ZWJ, and escaped identifier forms
---*/
const ℘ = 1;
const ℮ = 2;
const ゛ = 3;
const ゜ = 4;
const a·b = 5;
const c\u0387d = 6;
const e\u1369f = 7;
const g\u{19DA}h = 8;
const i\u200Cj = 9;
const k\u200Dj = 10;
assert.sameValue(℘ + ℮ + ゛ + ゜, 10);
assert.sameValue(a·b, 5);
assert.sameValue(a\u00B7b, 5);
assert.sameValue(c\u0387d, 6);
assert.sameValue(e\u1369f, 7);
assert.sameValue(g\u{19DA}h, 8);
assert.sameValue(i\u200Cj, 9);
assert.sameValue(k\u200Dj, 10);
assert.sameValue(\u2118, 1);
assert.sameValue(\u212E, 2);
const obj = { ℘: 1, a·b: 2, c\u0387d: 3 };
assert.sameValue(obj.℘ + obj.a·b + obj.c\u0387d, 6);
assert.sameValue(obj["℘"], 1);
