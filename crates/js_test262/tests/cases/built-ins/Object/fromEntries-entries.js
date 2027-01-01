/*---
description: Object.fromEntries and Object.entries roundtrip
---*/
const obj = Object.fromEntries([["x", 1], ["y", 2]]);
assert.sameValue(obj.x, 1);
assert.sameValue(obj.y, 2);
const keys = Object.entries(obj).map((e) => e[0] + "=" + e[1]).join(",");
assert.sameValue(keys, "x=1,y=2");
