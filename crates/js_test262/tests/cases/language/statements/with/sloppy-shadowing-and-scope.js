/*---
description: Sloppy with resolves properties, prototypes, assignments, nested scopes, and closures
---*/
var x = "outer";
var obj = { x: "inner", y: 1 };
var proto = { p: "proto" };
Object.setPrototypeOf(obj, proto);

with (obj) {
    assert.sameValue(x, "inner");
    assert.sameValue(p, "proto");
    assert.sameValue(typeof y, "number");
    assert.sameValue(typeof missing, "undefined");
    x = "changed";
    var z = x;
    assert.sameValue(z, "changed");
    let fn = () => x;
    assert.sameValue(fn(), "changed");
    with ({ x: "nested" }) {
        assert.sameValue(x, "nested");
    }
    assert.sameValue(x, "changed");
}
assert.sameValue(x, "outer");
assert.sameValue(obj.x, "changed");
assert.sameValue(z, "changed");

var obj2 = { v: "first" };
var v = "outerV";
var captured;
with (obj2) {
    captured = () => v;
}
obj2.v = "second";
assert.sameValue(captured(), "second");
assert.sameValue(v, "outerV");
