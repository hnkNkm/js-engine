/*---
description: Array.prototype methods operate generically on array-like objects
---*/
const o = { 0: "a", 1: "b", 2: "c", length: 3 };

const seen = [];
Array.prototype.forEach.call(o, function (v, i) {
    seen.push(i + ":" + v);
});
assert.sameValue(seen.join(","), "0:a,1:b,2:c");
assert.sameValue(
    Array.prototype.map.call(o, function (v, i) { return v + i; }).join(","),
    "a0,b1,c2"
);
assert.sameValue(
    Array.prototype.filter.call(o, function (v) { return v !== "b"; }).join(","),
    "a,c"
);
assert.sameValue(
    Array.prototype.reduce.call(o, function (a, b) { return a + b; }, ""),
    "abc"
);
assert.sameValue(
    Array.prototype.reduceRight.call(o, function (a, b) { return a + b; }, ""),
    "cba"
);
assert.sameValue(Array.prototype.join.call(o, "-"), "a-b-c");
assert.sameValue(Array.prototype.slice.call(o, 1).join(","), "b,c");
assert.sameValue(Array.prototype.indexOf.call(o, "b"), 1);
assert.sameValue(Array.prototype.lastIndexOf.call(o, "a"), 0);
assert.sameValue(Array.prototype.includes.call(o, "c"), true);
assert.sameValue(Array.prototype.includes.call(o, "z"), false);
assert.sameValue(Array.prototype.every.call(o, function (v) { return typeof v === "string"; }), true);
assert.sameValue(Array.prototype.some.call(o, function (v) { return v === "b"; }), true);
assert.sameValue(Array.prototype.find.call(o, function (v) { return v === "c"; }), "c");
assert.sameValue(Array.prototype.findIndex.call(o, function (v) { return v === "b"; }), 1);
assert.sameValue(Array.prototype.at.call(o, -1), "c");

const target = { 0: 1, 1: 2, length: 2 };
assert.sameValue(Array.prototype.push.call(target, 3), 3);
assert.sameValue(target[2], 3);
assert.sameValue(Array.prototype.pop.call(target), 3);
assert.sameValue(target.length, 2);
assert.sameValue(Array.prototype.shift.call(target), 1);
assert.sameValue(target[0], 2);
assert.sameValue(Array.prototype.unshift.call(target, 0), 2);
assert.sameValue(target[0], 0);
assert.sameValue(target[1], 2);
const concat = Array.prototype.concat.call({ 0: "x", length: 1 }, ["y"]);
assert.sameValue(concat.join(","), "x,y");

// Fast paths for real arrays are preserved.
assert.sameValue([1, 2, 3].map(function (x) { return x * 2; }).join(","), "2,4,6");
assert.sameValue([1, 2, 3].filter(function (x) { return x > 1; }).join(","), "2,3");
