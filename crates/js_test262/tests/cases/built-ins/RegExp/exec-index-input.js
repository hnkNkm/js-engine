/*---
description: RegExp.prototype.exec attaches index and input properties
---*/
const m = /bar(\d+)/.exec("foo-bar99-end");
assert.sameValue(m[0], "bar99");
assert.sameValue(m[1], "99");
assert.sameValue(m.index, 4);
assert.sameValue(m.input, "foo-bar99-end");
