/*---
description: Sloppy delete through with removes object properties and preserves outer bindings
---*/
var obj = { d: 1, keep: 2 };
var d = "outerD";
with (obj) {
    assert.sameValue(delete d, true);
    assert.sameValue("d" in obj, false);
    assert.sameValue(d, "outerD");
    assert.sameValue(delete missing, true);
    assert.sameValue(delete keep, true);
    assert.sameValue("keep" in obj, false);
}
assert.sameValue(d, "outerD");
assert.sameValue("keep" in obj, false);

var unscopableObj = { a: 1 };
unscopableObj[Symbol.unscopables] = { a: true };
var a = "outerA";
with (unscopableObj) {
    assert.sameValue(delete a, false);
    assert.sameValue(a, "outerA");
}
assert.sameValue(unscopableObj.a, 1);

var deletable = { a: 1 };
var outerA = "outerA";
with (deletable) {
    assert.sameValue(delete a, true);
    assert.sameValue("a" in deletable, false);
    assert.sameValue(outerA, "outerA");
}
