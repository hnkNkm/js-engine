/*---
description: missing identifier reads throw ReferenceError while typeof is safe
---*/
var readError = false;
try {
    definitelyNotDeclared;
} catch (e) {
    readError = e instanceof ReferenceError;
}
assert.sameValue(readError, true);
assert.sameValue(typeof definitelyNotDeclared, "undefined");
assert.sameValue(globalThis.definitelyNotDeclared, undefined);

definitelyNotDeclared = 10;
assert.sameValue(definitelyNotDeclared, 10);
assert.sameValue(globalThis.definitelyNotDeclared, 10);
