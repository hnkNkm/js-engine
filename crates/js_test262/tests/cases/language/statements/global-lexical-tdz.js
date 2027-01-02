/*---
description: top-level let bindings are in TDZ before initialization
---*/
var before = "";
try {
    typeof tdzBinding;
} catch (e) {
    before = e.name;
}
let tdzBinding = 42;
assert.sameValue(before, "ReferenceError");
assert.sameValue(tdzBinding, 42);
assert.sameValue(typeof globalThis.tdzBinding, "undefined");
