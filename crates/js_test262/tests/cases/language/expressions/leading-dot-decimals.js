/*---
description: Leading-dot and trailing-dot decimal literals
---*/
assert.sameValue(.5, 0.5);
assert.sameValue(.5624, 0.5624);
assert.sameValue(.01, 0.01);
assert.sameValue(.5e2, 50);
assert.sameValue(.5E-2, 0.005);
assert.sameValue(1., 1);
assert.sameValue(1.e2, 100);
assert.sameValue(1..toString(), "1");
assert.sameValue((1.0).toString(), "1");
assert.sameValue((.5).toString(), "0.5");
let x = .5;
assert.sameValue(x, 0.5);
