/*---
description: Array.prototype copyWithin, keys/values/entries iterators, and toLocaleString
---*/
const a = [1, 2, 3, 4, 5];
assert.sameValue(a.copyWithin(0, 3), a);
assert.sameValue(a.join(","), "4,5,3,4,5");
assert.sameValue([1, 2, 3, 4, 5].copyWithin(1, 0, 3).join(","), "1,1,2,3,5");

const obj = { 0: "a", 1: "b", 2: "c", 3: "d", length: 4 };
Array.prototype.copyWithin.call(obj, 0, 2);
assert.sameValue([obj[0], obj[1], obj[2], obj[3]].join(","), "c,d,c,d");

const arr = [10, 20, 30];
assert.sameValue([...arr.keys()].join(","), "0,1,2");
assert.sameValue([...arr.values()].join(","), "10,20,30");
assert.sameValue(
    [...arr.entries()].map(function (e) { return e.join(":"); }).join(","),
    "0:10,1:20,2:30"
);
const iter = arr.keys();
assert.sameValue(iter[Symbol.iterator]() === iter, true);
assert.sameValue(iter.next().value, 0);

const arrayLike = { 0: "p", 1: "q", length: 2 };
assert.sameValue([...Array.prototype.keys.call(arrayLike)].join(","), "0,1");
assert.sameValue([...Array.prototype.values.call(arrayLike)].join(","), "p,q");
assert.sameValue(
    [...Array.prototype.entries.call(arrayLike)]
        .map(function (e) { return e.join(":"); })
        .join(","),
    "0:p,1:q"
);

assert.sameValue([1, 2, 3].toLocaleString(), "1,2,3");
assert.sameValue([1, [2, 3]].toLocaleString(), "1,2,3");
assert.sameValue(
    Array.prototype.toLocaleString.call({ 0: "x", 1: "y", length: 2 }),
    "x,y"
);
