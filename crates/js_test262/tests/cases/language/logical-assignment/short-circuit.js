/*---
description: Logical assignment operators &&=, ||=, ??=
features: [logical-assignment-operators]
---*/
let a = true;
a &&= 42;
assert.sameValue(a, 42);
a = false;
a &&= 99;
assert.sameValue(a, false);

let b = 0;
b ||= 7;
assert.sameValue(b, 7);
b ||= 99;
assert.sameValue(b, 7);

let c = null;
c ??= "ok";
assert.sameValue(c, "ok");
c ??= "no";
assert.sameValue(c, "ok");
let d = 0;
d ??= 5;
assert.sameValue(d, 0);
