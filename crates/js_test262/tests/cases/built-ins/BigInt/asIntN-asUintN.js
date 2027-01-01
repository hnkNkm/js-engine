/*---
description: BigInt.asIntN and BigInt.asUintN clamping
features: [BigInt]
---*/
assert.sameValue(BigInt.asUintN(8, 257n), 1n);
assert.sameValue(BigInt.asUintN(8, -1n), 255n);
assert.sameValue(BigInt.asIntN(8, 128n), -128n);
assert.sameValue(BigInt.asIntN(8, 127n), 127n);
