/*---
description: Leading-dot and trailing-dot decimals in expressions, exponents, and ASI
---*/
assert.sameValue(.5 + .25, 0.75);
assert.sameValue(.5e+2, 50);
assert.sameValue(.5e-2, 0.005);
assert.sameValue(0.5, .5);
assert.sameValue(1., 1);
assert.sameValue(1.e+2, 100);
assert.sameValue(typeof .5, "number");
assert.sameValue(String(.5), "0.5");
assert.sameValue(1..toString(), "1");
assert.sameValue((1.0).toString(), "1");
let a = .5
let b = .25
assert.sameValue(a + b, 0.75);
const obj = { value: .5 };
assert.sameValue(obj.value, 0.5);
assert.sameValue(2 * .5 + .5, 1.5);
