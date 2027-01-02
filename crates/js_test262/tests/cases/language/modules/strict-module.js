/*---
description: modules are always strict even without a directive
flags: [module]
---*/
let threw = false;
try {
    moduleStrictUndeclared = 1;
} catch (e) {
    threw = e instanceof ReferenceError;
}
assert.sameValue(threw, true);
assert.sameValue(typeof moduleStrictUndeclared, "undefined");

function moduleThis() {
    return this;
}
assert.sameValue(moduleThis(), undefined);
assert.sameValue(typeof moduleMissingIdentifier, "undefined");

export const ok = true;
