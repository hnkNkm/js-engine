/*---
description: Number.isSafeInteger, toExponential, toPrecision, and constants
---*/
assert.sameValue(Number.isSafeInteger(42), true);
assert.sameValue(Number.isSafeInteger(Number.MAX_SAFE_INTEGER + 1), false);
assert.sameValue((1234.5).toExponential(2), "1.23e+3");
assert.sameValue((123.456).toPrecision(4), "123.5");
assert.sameValue(Number.POSITIVE_INFINITY, Infinity);
assert.sameValue(Number.isNaN(Number.NaN), true);
