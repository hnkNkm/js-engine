/*---
description: strict script rejects undeclared assignment and preserves undefined/null this
flags: [onlyStrict]
---*/
let threw = false;
try {
    strictUndeclaredAssignment = 1;
} catch (e) {
    threw = e instanceof ReferenceError && e.name === "ReferenceError";
}
assert.sameValue(threw, true);
assert.sameValue(typeof strictUndeclaredAssignment, "undefined");
assert.sameValue("strictUndeclaredAssignment" in globalThis, false);

function returnThis() {
    return this;
}
assert.sameValue(returnThis(), undefined);
assert.sameValue(returnThis.call(null), null);
assert.sameValue(returnThis.apply(undefined), undefined);
assert.sameValue(typeof anotherMissingIdentifier, "undefined");
