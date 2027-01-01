/*---
description: Proxy.revocable throws TypeError after revoke()
features: [Proxy]
---*/
const rev = Proxy.revocable({ x: 1 }, {});
assert.sameValue(rev.proxy.x, 1);
rev.revoke();
assert.throws(TypeError, function() {
    rev.proxy.x;
});
