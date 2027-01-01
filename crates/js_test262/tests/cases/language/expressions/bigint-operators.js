/*---
description: BigInt arithmetic, comparison, and bitwise operators
features: [BigInt]
---*/
assert.sameValue(typeof 1n, "bigint");
assert.sameValue((100000000000000000000n + 23n).toString(), "100000000000000000023");
assert.sameValue(2n ** 10n, 1024n);
assert.sameValue(1n == 1, true);
assert.sameValue(1n === 1, false);
assert.sameValue((0b1101n & 0b1011n), 0b1001n);
