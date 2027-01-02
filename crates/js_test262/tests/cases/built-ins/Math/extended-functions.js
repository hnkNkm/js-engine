/*---
description: Math constants, inverse/hyperbolic functions, expm1/log1p, and fround
---*/
assert.sameValue(Math.SQRT1_2, 0.7071067811865476);
assert.sameValue(Math.LN10, 2.302585092994046);
assert.sameValue(Math.LOG2E, 1.4426950408889634);
assert.sameValue(Math.LOG10E, 0.4342944819032518);
assert(Math.abs(Math.acos(0.5) - 1.0471975511965979) < 1e-12, "acos");
assert(Math.abs(Math.asin(0.5) - 0.5235987755982989) < 1e-12, "asin");
assert(Math.abs(Math.atan(1) - Math.PI / 4) < 1e-12, "atan");
assert(Math.abs(Math.atan2(1, 1) - Math.PI / 4) < 1e-12, "atan2");
assert.sameValue(Math.acosh(1), 0);
assert.sameValue(Math.asinh(0), 0);
assert.sameValue(Math.atanh(0), 0);
assert.sameValue(Math.cosh(0), 1);
assert.sameValue(Math.sinh(0), 0);
assert.sameValue(Math.tanh(0), 0);
assert.sameValue(Math.expm1(0), 0);
assert.sameValue(Math.log1p(0), 0);
assert.sameValue(Math.fround(1.1), 1.100000023841858);
assert.sameValue(Math.fround(1e40), Infinity);
assert.sameValue(Math.acos(2), NaN);
assert.sameValue(Math.log1p(-2), NaN);
assert.sameValue(Math.log10(1000), 3);
assert.sameValue(Math.log2(8), 3);
assert.sameValue(Math.trunc(-3.7), -3);
assert.sameValue(Math.sign(-4), -1);
assert.sameValue(Math.imul(0xffffffff, 5), -5);
