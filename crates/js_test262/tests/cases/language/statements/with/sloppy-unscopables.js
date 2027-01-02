/*---
description: with honors truthy, falsy, and inherited Symbol.unscopables entries
---*/
var obj = { a: 1, b: 2, c: 3 };
obj[Symbol.unscopables] = { a: true, b: false, c: 1 };
var a = "outerA";
var b = "outerB";
var c = "outerC";

var seen = [];
with (obj) {
    seen.push(a, b, c, typeof a);
    a = "newA";
    b = "newB";
    c = "newC";
}
assert.sameValue(seen.join(","), "outerA,2,outerC,string");
assert.sameValue(a, "newA");
assert.sameValue(b, "outerB");
assert.sameValue(c, "newC");
assert.sameValue(obj.a, 1);
assert.sameValue(obj.b, "newB");
assert.sameValue(obj.c, 3);

var parent = {};
parent[Symbol.unscopables] = { hidden: true, shown: false };
var child = Object.create(parent);
child.hidden = "childHidden";
child.shown = "childShown";
var hidden = "outerHidden";
var shown = "outerShown";
with (child) {
    assert.sameValue(hidden, "outerHidden");
    assert.sameValue(shown, "childShown");
}

var noBlock = { x: 10 };
noBlock[Symbol.unscopables] = undefined;
var x = "outerX";
with (noBlock) {
    assert.sameValue(x, 10);
}
