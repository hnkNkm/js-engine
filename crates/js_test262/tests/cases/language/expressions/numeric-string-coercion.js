/*---
description: Numeric string coercion in arithmetic, bitwise, exponent, and radix operations
---*/
assert.sameValue("2" * 3, 6);
assert.sameValue("5" - 2, 3);
assert.sameValue("8" / 2, 4);
assert.sameValue("5" % 2, 1);
assert.sameValue("5" & 3, 1);
assert.sameValue("5" | 2, 7);
assert.sameValue("5" ^ 3, 6);
assert.sameValue("2" ** 3, 8);
assert.sameValue("0x10" * 2, 32);
assert.sameValue(" 4 " * 2, 8);
assert.sameValue("1e2" - 1, 99);
assert.sameValue("" * 2, 0);
assert.sameValue("2" / "4", 0.5);
assert.sameValue("2" ** "3", 8);
assert.sameValue("0b101" * 2, 10);
assert.sameValue("0o10" * 2, 16);
assert.sameValue(" 0x10 " * 2, 32);
assert.sameValue("Infinity" * 2, Infinity);
assert.sameValue("-Infinity" * 2, -Infinity);
assert.sameValue(Number.isNaN("abc" * 2), true);
assert.sameValue(Number.isNaN("-0x10" * 1), true);
assert.sameValue(Number.isNaN("1px" - 1), true);
assert.sameValue(Number.isNaN(" " * 2), false);
assert.sameValue(" " * 2, 0);
