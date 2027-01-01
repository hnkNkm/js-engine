/*---
description: String.prototype.matchAll iterates matches with index and input
---*/
const matches = [..."a1b22".matchAll(/(\d+)/g)];
assert.sameValue(matches.length, 2);
assert.sameValue(matches[0][1], "1");
assert.sameValue(matches[0].index, 1);
assert.sameValue(matches[1][1], "22");
assert.sameValue(matches[1].index, 3);
assert.throws(TypeError, function() {
    "abc".matchAll(/a/);
});
